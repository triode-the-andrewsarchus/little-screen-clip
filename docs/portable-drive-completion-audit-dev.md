# Portable-drive completion audit

## Rebase onto `d020cc0af`

Files now applies indexing exclusions to recursive photo discovery, cached
features, model input and photo GPS scans. Explicit reads remain available.
Drive preferences share the current settings lock. Launcher shutdown retains
the daemon while it drains accepted work. The packaging and IPC tests use
owned subprocesses and wait for discovery before selecting a drive.

The following checks use disposable media or owned directories.

- Thirty native filesystem checks passed across FAT32, exFAT and NTFS3.
  These cover conflict recovery, case aliases, catalog exclusions with full
  sync and backup inclusion, source changes and guarded reads.
- The daemon policy matrix passed all 77 available cases. Seven consumers
  (Shelf summaries, image ordering, audio discovery, GPS locations, photo
  traversal, feature caching and search extraction) verified exclusion and
  re-enabling through literal, symbolic and bind paths on FAT32, exFAT and
  NTFS3. FAT32 and exFAT also exercised case aliases. The default NTFS3
  mount did not expose the uppercase alias.
- Fourteen real FUSE tests passed. Native image coverage also checks time
  precision and a surviving bind after covering the original image mount.
  On FAT32, exFAT and NTFS3, the guest changed the backing of a live
  read-only loop to a byte-identical image. Both a previously opened handle
  and a new catalog open returned `ESTALE`. The guest paused its UDisks
  monitor while replacing the image to keep the mount itself unchanged.
- The private desktop exercised RAM eligibility, refusals at the capacity
  and memory limits, and successful admission in both Light and Dark. It
  also saved both flags unchanged for whole-drive and folder settings
  beyond the first status page in Dark.
- Five guest RAM cases covered admission limits, memory pressure, tmpfs
  exhaustion, live helper loss and interrupted writeback. A separate gated
  write recovered 262,144 acknowledged bytes and 10 stored bytes whose reply
  was lost when the helper died. The writer observed a connection error.
- An owned million-file tree took 9.18 seconds to create. Exclusion completed
  in 6.82 ms. The capped scan recorded 1,000 entries in 77.48 ms with a
  598,016-byte database and 19,788 KiB peak RSS. This measured bounded
  traversal. The database held only the capped result.
- Both Btrfs delta cases passed. The 8 MiB image retained 8,126,464 shared
  bytes and 262,144 exclusive bytes after a small edit. Watch overflow and
  fallback recovery passed on all three guest filesystems.

## Merge review after the rebase

This section and the rebase results above supersede the historical ledger
for the cases they cover.

- **Desktop workflow (7.5).** Both Light and Dark passed 58 observations
  in the private Weston/Niri session. These included union enrollment,
  first-use backup configuration, exclusion of a subtree from a catalog,
  browsing the offline RAM copy and mounted catalog, and a reconnect
  conflict. The fixture checked the contents of both variants in both
  locations before opening the conflict in Jobs.
- **Status and conflict review (1.5, 7.2, 7.5).** Files follows the daemon's
  continuation in Jobs and keeps its live first page separate. A private
  desktop run enrolled two folders with different contents for each
  of 101 matching filenames. It acknowledged the oldest conflict on page
  two, checked that all 100 others were unresolved, verified both variants
  in both directories and returned to page one. A separate test checked
  recovery records on page two, an exact 100-record boundary and a damaged
  record on the next page. The UI test replaced a conflict between mouse
  press and release and verified that the click acknowledged neither row.
- **Backup and RAM recovery (7.1, 7.5).** The desktop exercised live staging
  progress, cancelled a held write, verified the previous backup and
  completed a retry. A separate run blocked publication of the current
  pointer, killed the fixture daemon and inspected the retained artifact
  in Jobs. After access was restored, another restart published the prepared
  version and left the previous version readable. The RAM restart case
  verified an offline edit, export without acknowledging a drive flush
  and writeback after reconnection.
- **Mixed catalog versions (6.7, 6.8).** The retained version-1 helper from
  revision `e8636f5be` rejected a typed catalog before mounting it. The
  fixture used a version-1 registry to isolate the catalog version check.
  All 14 real FUSE catalog checks also passed.
- **Filesystem support (6.2, 6.3, 7.3).** The policy results above apply to
  default NTFS3, FAT32 and exFAT. NTFS3 with `nocase` is explicitly
  unsupported. The developer guide records the independent cold-remount
  driver failure. The daemon does not enforce mount options.
- **Verification (7.7).** The workspace built and formatting passed. All
  341 active drive tests passed. With four test threads, all 1,057 active
  Files library tests passed. The relocated GoAT helper test failed twice
  in parallel and passed with the diagram suite running serially. All six
  worker dispatch tests passed. Workspace checks still have 17 Workbench
  failures reproduced on the baseline and strict Clippy errors in unchanged
  optics and geography code. The architecture comparison flagged duplication
  and complexity. Removing a redundant RAM connection lookup reduced the
  work on every poll. Clone group count, dependency cycle count and average
  and maximum complexity were unchanged from the start of this review.

These checks cover the identified merge issues. They do not extend the
earlier measurements to an uncapped million-entry database or establish
coverage of every hardware interruption and authorization failure.

## Architecture review after the merge checks

The comparison uses the requested target `d020cc0af` and the review starting
point `b1f8d7238`. Older percentages below describe different workspaces.

| Repository measurement | Target | Before review | After review |
| --- | ---: | ---: | ---: |
| Duplicated lines | 5.07% | 4.85% | 4.85% |
| Clone groups | 4,676 | 4,809 | 4,807 |
| Mean cyclomatic complexity | 3.58 | 3.60 | 3.60 |
| Maximum cyclomatic complexity | 274 | 274 | 274 |

The checker still reports a regression. Of the added fragments in the initial
comparison, 95 were in the vendored FUSE library. The review consolidated
repeated preparation failures in the storage coordinator and removed the
second implementation of the saved catalog menu. All 44 clone reports in
the comparison with the review starting point matched an existing pair of
files with the same line and token counts. The last comparison reported no
new complexity hotspots. Publication and synchronization remain the most
complex storage paths. Keep their identity checks, cancellation boundaries
and durability ordering explicit when changing them.

The two cycle reports added by the branch were single Python methods in the
test harness. One called a temporary directory's cleanup method and the
other closes the QMP reader and socket. The admission fixture now registers
cleanup as each resource is acquired. Neither report describes recursion
between components.

Files now waits for local submissions to reach a reply before closing.
Accepted operations continue under the daemon. Eject uses the full daemon
inventory even when the relevant pair lies beyond the first status page.
Regression tests also cover nested drive roots, expiring sidebar entries
and stable conflict actions. The interactive example in the
[portable drives guide](File%20Manager/portable-drives-user.md) uses a
private in-memory conflict.

### Verification after the architecture review

The private desktop passed 58 observations in each theme. A separate Dark
run exercised the second page of conflicts. All 341 active service tests,
14 real FUSE catalog tests, three daemon drive tests and both admission
tests passed. The offline RAM restart test now waits for the kernel watch
before the edit and for rediscovery before checking routine scans. It
passed three consecutive runs with those checks.

The 24 focused Files tests, 58 shared UI tests and ten Files integration
tests passed. The full Files library run had 1,059 passes, two office
preview timeouts and 40 ignored tests. Both previews passed in isolation.
The diagram suite passed with the Java runtime limited to two processors
after a timeout under load. The workspace Clippy run and targeted checks
together reproduced the same 18 diagnostics in unchanged optics and
geography code.

The site built 69 guides, 189 screens and 177 strip pages. On this loaded
host the unrelated orbital viewer exceeded the 15-second render deadline.
The successful build used a local 60-second deadline with the original
sandbox and fixtures.

## Historical implementation record

The following ledger and checkpoints describe the original branch. Commit
identifiers in this section refer to its history before the rebase. The cold
NTFS3 `nocase` driver failure remains a separate compatibility limitation.

Audit starting revision: `7202c4ec`. Personal `.cargo/config.toml` and `config.toml` edits remain outside the task. Existing evidence is recorded in `docs/portable-drives-dev.md`; further tests must match each requirement's scope. Host gates do not excuse independent implementation work.

## Concrete remaining acceptance targets

The numbered table remains the requirement ledger. The next checks for its open
rows are these observed gaps, with their implementation or test scope kept
explicit:

- **Coordinator and mutation admission (1.5/1.6):** finish the remaining root-admission and managed-view/image-lifetime review. Native cold case-fold and bind aliases now reject recursive enrollment before destination creation.
- **RAM fault/scale acceptance (7.1/7.6):** the live-helper-loss and recovery check now passes; finish the remaining unconfirmed-effect and combined pressure/measurement reports, distinguishing acknowledged content from uncertain effects.
- **Backup acceptance:** the read-only collection desktop flow now passes with actual PAM dismissal/approval in dark and light appearances. File-backup admission and collection requirements 4.1/4.3 and image-provider requirement 5.6 are complete; cross-cutting mutation/lifetime and final delivery checks remain under their own rows.
- **No-index consumers (6.2/6.3):** finish end-to-end exclusion checks through filesystem aliases. Offline/remount redaction (6.4) now passes native and dark/light desktop acceptance. Device-only rules have retained, conditional review/removal and explicit publication status. The cold NTFS3 nocase failure retains its explicit failed compatibility disposition; safe cold-mode coverage is not claimed.
- **Catalog providers (6.7/6.8):** finish the remaining uncertainty/precision and provider-transition review against the held-descriptor and no-self-recursion requirements.
- **Delivery acceptance (7.1–7.7):** finish required scale reports and current workspace tests; recheck lints after the remaining changes. The isolated policy-publication probe failure recorded below remains unexplained despite successful reruns.

| Plan item | Audit status | Current evidence / remaining work |
| --- | --- | --- |
| 1.1 | Complete | Numeric parent/partition capacities, stable filesystem/PARTUUID evidence, read-only state and mount routing are covered by discovery tests and native authority fixtures. The new actual GPT reconnect fixture preserves enrollment across changed /dev/loopN partition paths, disk sequences and mount directories on FAT32/exFAT/NTFS; parent capacity matches the whole backing image while partition capacity matches the selected partition. See the native reconnect checkpoint. |
| 1.2 | Complete | Actual duplicate GPT partition IDs suspend automatic writes, retain queued local edits and resume after the clone is detached on FAT32/exFAT/NTFS; explicit sync refuses and the clone image hash stays unchanged. Missing PARTUUID now has explicit filesystem-UUID disclosure and enrollment in Pair/backup review, stable local records and fs-UUID buckets across restart. Native whole-volume sources and dark/light IPC-driven UI checks pass. Neither-UUID enrollment refuses without creating its target. See the filesystem fallback checkpoint. |
| 1.3 | Complete | Reloadable DriveConfig and guarded setting-preserving preference writes pass lazy selection, restart, raw-path, comment, symlink, permission and concurrent/replaced-file tests. Public invalid-field reloads preserve runtime/durable settings before destination creation. Native FAT32/exFAT/NTFS live-session tests cover all five reservation reductions, exact retained limits, future memory/capacity/directory admissions, continued writeback, catalog limits, backup destination/retention and restart from a saved configuration. Daemon IPC now names the asynchronous settings operation and reports admission refusal. See the live configuration checkpoint. |
| 1.4 | Complete | SQLite operations/baselines/conflicts and durable backup manifests now exist; ready-publication recovery is fault-tested. RAM preflight/allocation journals and atomic session/pair enrollment now recover unpublished setup without deleting published data. Ordinary sync installs/removals now have per-path receipts and separate confirmed counters, atomically committed with common baselines; cancellation, journal faults, killed-worker startup and native retry checks pass. Partition preflush now retains the same receipts under its parent eject or backup job. Native cancellation/replug preserves earlier completed files and their receipts. RAM exports now record destination, inventory coverage and committed files/links. Startup distinguishes an interrupted export from one durably completed before the worker reported back. Conflict copies now retain per-file origin, target and fingerprint receipts distinct from common sync writes. A completed file or image backup now records its published version, path and byte count with the job. A file backup records flushed files and links during staging, with source inventory coverage. Partition-image staging is journaled before payload writes and can be retired after restart when the storage identity can be confirmed. Startup and pair retry now publish recorded common effects under the original job even with the drive offline. Before confirmation, incomplete ordinary installs and file deletions recover through union rather than an uncertain baseline. Empty-directory removal intent also invalidates the old baseline when its outcome is uncertain. Propagated file and symlink deletions now record their rollback address before moving user data aside. Reopened state restores a verified quarantine before a retry and keeps earlier completed receipts. Btrfs staging receipts now survive synchronization of other subvolumes on the same partition. Journaled symbolic-link replacement prevents interrupted link staging from entering a restarted union. |
| 1.5 | Partial | Bounded admission and retained operations now bind client UUIDs and serialized request fingerprints atomically. Concurrent retries, changed-parameter refusal, queue/transaction failure, completed/restarted results and orphaned-owner recovery are tested; per-item interrupted-operation reconciliation remains. Full reconciliation, RAM data population and RAM export now use four retained worker slots, coalesced per-pair events and conflicting-drive/destination deferral. A 100 GB sparse initial sync and a separate 1 GB RAM population both leave another pair responsive. RAM metadata preflight, quota admission, formatting and initial mounting now use one retained preparation worker; image preflush and unmount authorization now use a retained partition worker. Policy observation now uses one retained worker with latest-input coalescing, bounded rule waiters, fail-closed publication and actual-exit shutdown ownership. Controlled and real stopped-FUSE tests keep configuration and another pair responsive. Routine discovery/RAM-availability refreshes now use a retained coalescing worker; stale settings results are rejected, policy obtains fresh mount-bound inventory and shutdown drains actual probe lifetimes. Missing Save-RAM scheduling destinations are planned without creating them. Four retained read-only scheduling probes now move root/selector observations off the coordinator, preserve slots through cancellation and drain before shutdown; saturation, real stopped-FUSE and simultaneous RAM-setup delivery checks pass. Enrolled reconciliation root preparation now shares the four retained sync slots, compares current enrollment/RAM/managed inputs before dispatch, and repeats managed-path checks in the write worker; held and real stopped-FUSE cases pass. Explicit RAM recovery/availability and export-destination preparation now share the retained RAM worker, preserving helpers/claims through cancellation and shutdown; held recovery and stopped export targets leave other pairs live. Watch registration/traversal now use four retained slots with per-root admission and coordinator-only event routing; stopped-source, independent-registration and actual-exit retirement checks pass. Configuration reload destination preparation now has an independent retained worker and transactional metadata/quota publication; stopped-target, cancellation, stale-input and legacy-root checks pass. Explicit preference destination/file saves and reviewed-backup continuations now retain worker completion, claims and saved-effect receipts; real stopped-config-filesystem cancellation/shutdown and superseded-reload fixtures pass. File-backup/catalog root preparation now shares scheduling workers, retains prepared roots and rejects stale settings/root inputs before copying; host discovery-thread and five real stopped-FUSE scenarios pass. Eject/image/read-only root and sync-plan preparation now retain one existing partition-worker slot, preserve original scheduled drive facts and compare current settings/enrollment/RAM metadata before flushing; six held and nine stopped-FUSE scenarios pass. Automatic/pre-unmount iteration now includes legacy pairs beyond status pagination. Initial discovery and RAM allocation/view startup recovery now reuse retained workers, with held inventory/enrollment/fsck, orphaned-enrollment, uncertain optional-policy and actual-exit shutdown checks. Catalog startup cleanup and mount/unmount now use a retained control worker, preserving actual helper ownership, atomic publication/retirement and failed boundaries; held commands, real stopped-FUSE, orphan startup and beyond-page recovery pass. Image mount/unmount now shares the retained backup pool, with local effect journals that pause optional indexing before an unknown UDisks mount location is admitted. Held-authority, cancellation, receipt-fault and provable restart cases pass; Storage-maintenance state-root opening now runs inside its retained bulk worker; missing-root and real stopped-FUSE admission/cancellation checks pass. Metadata-measurement state-root opening now also runs on its existing retained bulk worker; live debugger observation and the complete seven-test accounting/cancellation suite pass. The broader root/loop-lifetime responsiveness matrices remain. Explicit pruning now binds device selectors before acceptance, outside admission locks, and does not resolve them on the coordinator; queued node reuse, offline stable IDs, clone refusal and shared held-inventory checks pass. Safety validation of configured ordinary roots can still wait on those filesystems; independent-sync checks here use one-shot reviewed destinations. Large-export responsiveness and remaining mount-control scheduling need further evidence. Normal daemon signal handling now closes admission under the admission lock, cooperatively cancels queued/active work and joins the owner from a blocking context. Accepted-record completion and singleton release are tested. Reconciliation now also checks recorded deletion quarantines before accepting a new comparison. Changed or occupied names leave the data and the recovery record available for review.  Confirmed RAM discard now shares retained RAM admission and worker ownership. Both installed kernels verify responsive independent controls/sync, actual-exit shutdown ownership and completed removal despite late cancellation; see the retained-discard checkpoint. |
| 1.6 | Partial | Pinned roots and overlap policy project bind subtrees into observed filesystem coordinates. Descriptor-free scheduling scopes retain that observation after pins retire; they cannot authorize payload access. Watch/cache retirement covers overlapping observed regions. Pure projection, real FUSE unmount and startup RAM-backing refusal pass. A final-file bind-mount payload escape is fixed; lookup now uses kernel NO_XDEV before foreign metadata/open hooks, and the retained input still must match the root's device and mount ID. Guest tests prove same-device and cross-device leaf binds cannot supply hashes or backup contents on FAT32/exFAT/NTFS. Observed directory/file bind aliases now share core mount coordinates, with stale-context refusal and native FAT32/exFAT/NTFS policy tests. Cold case-fold aliases now reject recursive enrollment before destination creation, in both root-open orders and through bind aliases, on native FAT32/exFAT/default NTFS3 and kernel NTFS. Descriptor-free and planned scopes retain overlap, while unrelated same-filesystem folders remain independent. The wider mutation-admission matrix, remaining managed-root/image coverage and full authorized-device lifetimes still need the complete matrix. New Btrfs pairs retain the selected source directory identity. A different subvolume on the same partition refuses preparation before writes. The registered tree can reconnect at a new path. |
| 2.1 | Complete | Guarded partition/subtree enrollment and persistent pair identities are tested. A secondary Btrfs mount can resume automatic sync for the enrolled directory while the advertised mount stays in place. New bidirectional initial/replacement cases interrupt after the first durable file with cancellation, source disappearance, same-size/mtime source changes, destination changes or baseline-publication faults. Reopened registries retain only verified common baselines, preserve installed identities and recover without needless copies. Failed deletion-baseline commits cannot resurrect removed files. All 22 scenarios pass on host storage and real FAT32/exFAT/NTFS sources. See the common-baseline recovery checkpoint. Real Btrfs folder enrollment rejects an alternate subvolume after daemon restart and resumes automatic sync when the selected tree returns. Existing fingerprint evidence can identify older pairs for migration. |
| 2.2 | Complete | Native FAT32/exFAT/NTFS3 union and concurrent same-timestamp edits preserve both conflict variants. FAT32/exFAT case-fold collisions explicitly fail with both local originals retained. Real overflow recovers both-sided union and same-size/mtime conflicts through the live daemon without a GUI or periodic scan. Clean eject and changed device/mount-path reconnection preserve both offline edits. During actual USB removal with an ordinary sync write in flight, the completed installation and pending local edits survive. The daemon resumes union and conflict preservation automatically after restart and replug on each native filesystem. |
| 2.3 | Complete | Watch overflow clears the root observation epoch; coarse/unknown filesystems never reuse full-scan fingerprints. Full-scan fingerprint reuse additionally requires complete watch registration, while named paths retain fresh bounded comparisons. Native lost-event same-size/mtime conflicts and watcher-unavailable recovery pass. Execution now also enforces per-root cache capabilities, and directory-change fallbacks use fresh scans instead of inheriting named-path coverage. Poisoned-cache controls verify both branches and native coarse-source refusal. Current native hash/cache checks pass; reconnection and watcher integration remain separately tracked under 2.7/7.2. |
| 2.4 | Complete | Ordinary sync uses `.portable` and `.local` before the extension when those names are free. Native FAT32/exFAT/NTFS tests cover occupied preferred and hash-suffixed names, including an existing file with identical bytes. Sync preserves the ordinary files, selects an available variant name, and keeps one conflict across repeated reconciliation. Interrupted conflict outputs stay out of both named-event sync and the current full-scan union. Native retry verifies one conflict record, preserved originals and no duplicate ordinary copies. Conflict records and active path links now register atomically. Matching originals retire the active link so repeated concurrent edits can create another conflict. Current interrupted-conflict/provenance checks pass on FAT32, exFAT and NTFS3. File-manager notices now distinguish incomplete preservation from confirmed completion, including a later once-only completion notice. Case collisions inside a variant tree now keep the conflict incomplete and preserve both originals and any already verified output. |
| 2.5 | Complete | Native tests cover default restoration, delete-versus-edit and explicit deletion. A killed worker's recorded quarantine is restored before comparing against the current deletion preference on FAT32, exFAT and NTFS3. Incomplete coverage, journal-write failure, and changed or occupied quarantine recovery preserve user data. Bidirectional deletions and interrupted recovery also pass on the newer kernel ntfs driver. The ntfs-3g mount rejects the atomic no-overwrite rename for a drive-side deletion and now reports why. Quarantine crash recovery passes on native sources, with incomplete-coverage and cancellation checks in the host suite; watcher recovery remains separately tracked under 2.7. |
| 2.6 | Complete | Native file/directory name tables verify exact directory entries and bytes, or explicit refusal with originals retained. NTFS3 alternate-stream paths and FAT32/exFAT trailing dots/spaces are refused before installation. Real ntfs-3g tests verify literal colon names with the default profile and explicit refusal when Windows stream syntax is active. Native FAT32 refuses oversized sync paths before payload opens, preserves both originals, and continues unrelated writes in either direction. Full and named passes, RAM hash budgets and directory conflicts are covered. The newer kernel ntfs driver preserves literal colon names by default. Its documented Windows stream mode is guarded using the live superblock options, with parser coverage and a native fixture ready for a kernel that exposes the option. Native FAT32/exFAT passes report unrepresentable symlinks while committing independent copies. Leaf and directory conflicts preserve both originals, and completed receipts survive restart. New and replacement symlinks now require exact target bytes before publication and a verified installed link before a baseline commit. Native NTFS variants cover exact targets and occupied destinations. A refused rewrite and its retries preserve the original target and continue independent copies. Unverified staging links remain out of the union and are held for review. Native FAT32 and exFAT verify case collisions in full and named sync, preserve the distinct directory paths and continue unrelated copies. The tested NTFS and Btrfs profiles still copy distinct spellings. Reserved FAT32 and exFAT names and guarded NTFS stream addresses now leave the rest of sync live. Native tests retain source files and subtrees, resume after rename, and preserve literal VFAT CP932 and Unicode escape spellings. Sync content/metadata fidelity is now explicitly documented; existing checksummed backup manifests preserve source attributes and disclose destination omissions. The final focused native compatibility run passes 33 cases. See the requirement-level filename and metadata closure checkpoint. |
| 2.7 | Complete | Changed-file reconciliation, overflow invalidation and independent-drive scheduling tests pass. Coalesced path batches are shared and capped at 4096 paths/1 MiB; registration is incremental with 8192-watch/16 MiB/depth-256 budgets. Real repeated kernel overflow on FAT32/exFAT/NTFS rebuilds missed nested-directory watches; the live daemon recovers union/conflicts and later nested edits with a one-hour scan interval. Real watch-quota and instance-exhaustion recovery now retry at the periodic boundary, avoiding a continuous full-scan loop. Actual depth-256, 8,192-entry and 16 MiB path-accounting limits now retain partial coverage, leave an independent root responsive and recover nested notifications on periodic retry. A real permission-denied directory also recovers after access returns, without continuous full comparisons or premature complete-coverage claims. Real queue overflow while an automatic copy is held now recovers in both copy directions on FAT32, exFAT, NTFS3 and kernel NTFS. The new nested directory becomes watched before the copy is released, and union, conflicts, default restoration and later nested edits converge with no GUI or periodic scan. Close/write/move routing and the bounded named-event path remain verified by the watch and named-sync tests; reconnect comparison is also covered by 2.1/2.2 and native mount-refresh tests. See the watcher retry, overflow and active-copy checkpoints. |
| 3.1 | Complete | Parent-drive capacity, MemAvailable and expanded contents are checked before admission. Per-session and aggregate byte, inode and session reservations are configurable. Native tests cover the strict capacity boundary, separate tmpfs filesystems, shared bind aliases, session slots and actual inode exhaustion. The menu explains known capacity and resource limits, with the same reservation checks applied again after scanning. An egui menu test verifies the disabled tooltip, refusal to queue and successful queuing after the limit clears. |
| 3.2 | Complete | Pinned filesystem and effective-user write/search/read-only checks select a usable tmpfs; RAM and backup admission share the directory check. A disposable guest covers /tmp with each native FAT32/exFAT/NTFS mount: all 36 selection cases pass, including XDG/shm fallback, read-only/unavailable candidates, explicit overrides and writable-tmpfs /tmp preference. Positive cases create 0700 private directories/0600 images on verified tmpfs, mount/write/read/discard successfully. Existing quota/restart/unmount tests pass. See the RAM-directory checkpoint. |
| 3.3 | Complete | Bounded streaming runs on retained workers; initial and explicit-resume jobs use catch-up before successful ready publication. Per-file callback cases deterministically change a same-size/same-mtime source and add an unenumerated path after the first installation, with a one-pass negative control. Cancellation, missing source and changed source preserve accepted files, incomplete/paused state and pending work; verified retry enables browsing. Both cases pass on real FAT32/exFAT/NTFS sources and bounded RAM destinations. Live coordinator cancel/resume and 1 GB independent-session responsiveness pass. See the initial-population checkpoint. |
| 3.4 | Complete | RAM sidebar shows connection state and bounded observed pending-path counts, with explicit full-check/unknown states. Menus and Jobs show the stable drive ID, RAM path and last confirmed drive sync separately from export history. Native removal/offline restart/reconnect and dark/light UI acceptance pass; acknowledgements preserve newer events and exports cannot advance drive confirmation. Counts remain advisory and never authorize eject/discard. See the RAM pending-status checkpoint. |
| 3.5 | Complete | Real bounded-media ENOSPC and controlled removal during a confirmed partial FUSE write pass. Failure/cancellation retain the original portable file, complete RAM edit, pending work and previous confirmation. Reconnect preserves both concurrent conflict variants and converges after catch-up. Full native FAT32/exFAT/NTFS3 and ntfs-3g volumes clean up owned staging, keep the previous confirmation and recover after capacity returns. Native read-only filesystems and read-only ntfs-3g mounts preserve complete RAM edits and recover after access returns. Controlled mid-write USB transport removal passes on all three kernel filesystems, including retained RAM, further same-file offline edits/export, owner restart, actual replug and verified staging cleanup before union. A second USB removal during staging cleanup passes on all three drivers, with the quarantine name reconciled on return. These checks prove removal retention, incomplete-flush reporting and return-time comparison required by 3.5. The Btrfs RAM fixture keeps edits after restart, refuses to write into an alternate subvolume, and flushes them when the originally enrolled tree returns. |
| 3.6 | Complete | Eject includes paused ready RAM mirrors and refuses incomplete population/failed preflush. Native tests also queue eject and unconfirmed discard behind a held write, preserve ownership through cancellation, keep unrelated controls responsive and retain terminal results after reconnect. The same paused-session preflush/queued-discard barrier now passes with native full and read-only FAT32/exFAT/NTFS sources. The native USB matrix also covers cancellation of a writeback, cancellation of queued eject and confirmed discard, and cancellation during eject preflush. The terminal results survive restart and successful retry. Explicit unconfirmed-discard refusal preserves dirty RAM before and after eject; accepted confirmed discard removes only its owned session. These checks cover the separate operations and confirmation contract required by 3.6. |
| 3.7 | Complete | Native quota, restart, directory-fsync kill and cancellation fixtures pass. Bounded guest tests prove available-memory admission refusal, underlying-tmpfs exhaustion/recovery, acknowledged external writes retained across abrupt daemon death while held open, 13 namespace/metadata edits without later data writes/fsync, and immutable-flag recovery with correctly refused truncation. The helper propagates eviction/operation errors and flushes successful mutations before acknowledgement. A live-helper-loss fixture now retains acknowledged edits while an external file remains open, keeps another pair live, recovers and exports offline, rejects writes through the dead old handle and preserves both reconnect conflict variants. Explicit durable save and documented reboot/tmpfs loss preserve the RAM-only design. This closes the recovery and runtime growth-limit behavior required by 3.7; unconfirmed-effect and scale reporting checks remain separately under 7.1/7.6. |
| 4.1 | Complete | Lazy selection produces a five-minute review bound to retained partition/destination roots. Cancel/expiry, replaced roots, changed partition facts, one-shot destination after preference changes and failed preference writes are backend-tested. Pending reviews are bounded and released before unmount. Dark/light focused UI runs prove cancellation, file backup publication, image review and reviewed read-only selection with native PAM approval/dismissal. Native cold alias/root admission tests reject recursive enrollment before destination creation. These cover lazy destination selection, retained output roots and overlap refusal required by 4.1; broader mutation admission remains under 1.6. |
| 4.2 | Complete | Checksummed SQLite manifests and current-version references survive reference-installation faults. Explicit pruning removes matching manifests and protects current across clock changes. Reviews show measured destination free space and a bounded standalone file-data estimate, with partial inventory disclosure. Full staged inventory rejects FAT32-incompatible sizes before copying. Independent image admission checks full-image space, and Btrfs reviews disclose uncertain allocation when sharing or sparsity is needed. |
| 4.3 | Complete | Bounded retries, metadata fidelity and hard-link preservation/reuse pass native checks. Read-only source guards now reject writable backing filesystems and policy loss on real FAT32/exFAT/NTFS, retaining current; ordinary live collection is preserved. Selectable reviewed/CLI read-only collection now owns flush/unmount/verified mount/copy/reader retirement/restoration. Real UDisks guest busy refusal, cancellation and late-cancel completion pass on all three source formats. Temporary mounts verify the original filesystem subtree and the known NTFS pathname options. Native kernel exFAT and kernel ntfs round trips through a userspace driver preserve the read-only backup and report a driver substitution on restoration. Temporary Btrfs collection selects the original identified subvolume and preserves its contents even when another subvolume is the default. The reviewed read-only Files flow now passes real PAM dismissal/approval in both appearances, with exact copied bytes, a verified manifest consistency record and restored writable mount mode. Available metadata and omissions are covered by the existing fidelity manifests and native guards; interruption coverage remains part of the cross-cutting 7.x delivery checks. |
| 4.4 | Complete | Review and execution validate access, tooling and the previous version. Native tests cover missing tooling, denied bucket access, invalid bases, destination history and sharing. A real quota limit or full filesystem imposed during a copy fails the job, retains current and permits retry. |
| 4.5 | Complete | Newly installed files are read back through the retained descriptor. A changed byte in a copied or reflinked output stops publication. Native FAT32, exFAT and NTFS sources retain exact prior bytes and confirm 256 KiB of exclusive Btrfs allocation for a 4 KiB edit after retry. |
| 4.6 | Complete | Explicit retention now protects open providers with cross-process directory leases and checks mounted catalogs beyond status pagination. Durable withdrawal/quarantine, paused recovery and unprivileged Btrfs fallback now pass targeted and native-image acceptance. Fresh unprivileged Btrfs acceptance covers seven abrupt-exit cleanup boundaries with repeated recovery and a still-sealed current version, active publication/control references, an independent FUSE reader with missing catalog status, and 10,000-file explicit/startup cleanup while controls and another pair progress. Allocation savings remain covered by 4.4/4.5. |
| 5.1 | Complete | Preflush and unmount run as retained stages. Real owned FUSE integration proves external-reader busy refusal, successful pin retirement, independent RAM writeback during a held unmount and retained completed eject after cancellation. Image cancellation after unmount prevents copy admission. Admission retains the device-node pin and checks its disk sequence across authorized image reads. Reviewed requests show exact capacity/destination/free bytes and bind the selected roots; non-Btrfs full-image space failure precedes unmount. Real guest UDisks/PolicyKit authorization, busy-source refusal and successful preflush/unmount/image/restoration now pass. Real USB removal and return during copying now pass on FAT32/exFAT/NTFS3. The desktop acceptance verifies password dismissal and approval through the installed systemd user service. Native unplug and reinsert now preserve the returned mount before request preparation, after command preparation, after unmount, and before image-read authorization. Removal during the old UDisks password wait reproduced an unwanted unmount. The new post-authorization helper preserves the returned mount through a real PAM prompt. Installed-session desktop dismissal and approval now pass for the guarded helper in dark and light appearances. |
| 5.2 | Complete | Real UDisks/PolicyKit tests prove authorized image reads, unprivileged denial and busy-device refusal on FAT32/exFAT/NTFS partitions. The installed systemd user service now also passes desktop approval and dismissal with the KDE PolicyKit agent registered for the logind Wayland session. Dismissal restores the mount without publishing, and approval publishes a verified image. |
| 5.3 | Complete | Exact authorized-device/image hashes, partition sizes, durable publication and checksummed source manifests pass on real FAT32/exFAT/NTFS GPT partitions. Manifests retain typed partition number/start/byte offset/logical sector size/type/label/flags and immediate containing-table type/identifier; unknown fields remain unknown. Native tests assert actual GPT layout and exact manifest retention. See the partition-layout checkpoint and its guest report. |
| 5.4 | Complete | Real Btrfs image delta and exact nonzero sectors pass; real non-Btrfs partition images now pass on FAT32/exFAT/NTFS with exact source SHA-256 and retained earlier images. Removal during copying preserves the current image, its manifest and the current reference on FAT32/exFAT/NTFS3. Copying and verification interruption now pass on FAT32/exFAT/NTFS3 with ordinary and Btrfs destinations. All twelve cases preserve the prior image, manifest and current reference, retain the exact failure across service restart, and retry successfully. Btrfs retries use delta collection, write less than one eighth of partition capacity and preserve the prior image checksum. Mounted-view and option preservation is covered by the completed restoration checks under 5.5. |
| 5.5 | Complete | Optional mounted-state restoration now retains actual cleanup completion after imaging, failure or cancellation, refuses changed device lifetimes and reports separate restoration failures without losing completed backups. Owned authority and real FUSE fixtures pass; Real authorized image success and mounted-state restoration now pass on all three guest source formats. An authorized copy interrupted by USB removal refuses to restore the returned device with a new disk sequence, preserves the prior image and succeeds on a new request. Restoration now requests the observed driver and known NTFS pathname options, then verifies the mounted filesystem subtree, driver and options. Native FAT32, NTFS3 nocase and ntfs-3g default/Windows preservation pass with permitted UDisks options. Kernel exFAT and kernel ntfs helper substitutions retain the completed image and report a separate restoration warning. Btrfs restores by the observed subvolume ID, even when the default points to a different tree. Native PAM approval, dismissal and prompt-time reinsertion preserve the completed image on all three filesystems. Installed-service desktop approval and dismissal pass in dark and light appearances, including user-level restored access and checksum retention of both backup versions. |
| 5.6 | Complete | Real UDisks loop setup/read-only mount/read/unmount passes for each native partition-image format, with EROFS on writes and ENOMEDIUM from the catalog before/after provider availability. exFAT FUSE image reads can use a verified SHA-256 fingerprint when the mount reports only whole seconds. Unproven revisions return ESTALE. Descriptor-bound cleanup retries recorded partial unmounts, rejects a reused loop and preserves actual detach results on FAT32/exFAT/NTFS with ordinary and Btrfs destinations. Known-host previous-boot cleanup also covers unrecorded setup, ready views and partial unmounts without touching reused loop numbers. Current-boot unidentified and absent legacy origins now refuse retries at every effect-bearing phase when the loop owner is missing, preserving the original journal and indexing hold. Native partial cleanup, including verified legacy attachment adoption and reused-loop refusal, passes on all three source formats with ordinary and Btrfs destinations. Broader catalog provider-transition acceptance stays with 6.8. |
| 6.1 | Complete | Version-2 paginated SQLite catalogs preserve raw names, numeric sizes/types, original modification/ctime fields, captured Drive and pinned source mount/namespace, explicit known/unknown driver precision, per-directory coverage and typed stage/reason/errno. Host permission/replacement/raw-name tests, indexed multi-page reads, real FUSE details/errors and native FAT32/exFAT/NTFS precision/metadata checks pass. See the typed catalog coverage checkpoint. |
| 6.2 | Partial | Independent catalog/search rules exist and full backup/sync inclusion is preserved. Read-only lookup loads whole-drive/folder settings independently of status pagination. Live equivalent folder spellings share effective flags, and explicit saves consolidate aliases transactionally. CLI writes require both flags, omitted subtrees work, and successful rule jobs publish exclusions before completion. Metadata observation runs off the coordinator. Explicit dated Jobs/CLI measurements separate required sync bookkeeping from optional catalogs and search. Device selectors bind to persistent IDs before acceptance. Queue-time device reuse, replay, clone refusal, offline editing, 1,100-rule migration rollback and dark/light editor checks pass. Observed bind aliases use descriptor-free coordinates and mount-lifetime checks. Offline normalized/raw-byte edits now survive daemon restarts, partition relocation and reuse of the old device selector. Native offline spelling/remount checks pass on FAT32, exFAT, default NTFS3 and kernel NTFS. Cold NTFS3 nocase lookup fails independently of the service on both installed kernels; that configuration remains open. Device-only rules now stay unbound, pause the affected optional indexing/catalog work and expose one reviewed record independently of pagination. New persistent rule creation refuses unidentified media. Exact-record removal, replacement-first handoff, restart/replay, publication failure and independent backup/sync inclusion are tested. |
| 6.3 | Partial | Search exclusion routing is reused by Shelf summaries, photo similarity, audio constellation discovery, image sorting, answer columns and worker-backed queries. Policy changes retire answer values and plans, image sort values, and search rows, explanations and preview permissions. A valid observation restarts the accepted query. The worker checks the original policy publication before preliminary and final delivery. Private desktop runs verify literal and semantic result removal and recovery in both appearances. Shared matching covers observed symlink and bind aliases, new mount events, renamed mount targets and retained offline observations. The current native matrix verifies name equivalence, moved mount targets and retained exclusions with the origin unmounted on FAT32, exFAT, NTFS3 (default and case-insensitive), and the newer kernel NTFS driver. The new Globe location scanner now has real cached-header withdrawal and policy-loss/late-delivery checks. Cold NTFS3 nocase remount coverage now exposes an independently reproduced driver failure; the earlier warm-name cases do not prove that mode safe. The background consumer inventory is complete at the checkpoint below; end-to-end alias checks still need verification. |
| 6.4 | Complete | Future scans honor subtree rules; durable cleanup intents wait for mounted readers, compact descendants and retain separate capture/redaction dates. Native FAT32/exFAT/NTFS3/kernel NTFS remount tests prove stale and legacy aliases remain pending despite source relocation/path reuse, exact saved names can be removed offline, and explicit whole-root cleanup clears remaining intents without source writes. Fresh root-guest desktop runs pass in dark/light with Not catalogued boundaries, pending-reader/error disclosure and explicit cleanup. The direct-FUSE subtype regression is fixed. See the offline redaction checkpoint. |
| 6.5 | Complete | Configurable entry/database-byte/depth/time budgets, explicit larger-run review and saved effective limits pass host/native checks and dark/light acceptance. The million-file fixture respects exclusions and caps. Reloadable catalog_workers defaults to one and admits 1..4 independent captures on the retained bulk pool; live increase/decrease, four simultaneous captures, overlapping-source serialization, queued backup exclusivity and concurrent shutdown/restart pass on host and FAT32/exFAT/NTFS. Journaled cancellation/restart cleanup and sealed publication pass all ten lifecycle cases on each format. See the catalog worker and capture lifecycle checkpoints. |
| 6.6 | Complete | Indexed 512-entry pages preserve raw names, stable inodes and resumable offsets without directory-wide sorts. Real FUSE verifies correct nested dot/parent inodes, the maximum signed cookie, invalid-row EOVERFLOW without server poisoning, partial-listing EIO, completed-parent ENOENT, typed metadata, signed dates, invalid-date EOVERFLOW and multi-megabyte descriptor-backed reads. Original special-file types/link bytes/device numbers remain inspectable through bounded metadata while inert entries skip content jobs. Twenty-two valid mutation calls return EROFS; descriptor access-mode errors retain Linux EINVAL/EBADF. See the inode, type and timestamp checkpoints. Provider revision policy and the broader provider-lifetime matrix remain separately tracked in 6.7/6.8. |
| 6.7 | Partial | Provider metadata/digests validate the same retained descriptor. A digest rejects changed bytes at the same size/mtime, and a stale newer backup falls back to an older match. An exFAT FUSE image with a rounded timestamp requires a saved digest or a bounded lookup of a checksummed file-backup manifest for the same captured root and revision. File backups require their captured directory identity, and metadata-only entries additionally require a verified matching-source manifest and retained-file checksum. Capture reuses verified current/historical file-backup and enrolled portable sync hashes without source payload reads. Sync reuse binds full revision, subtree, source birth identity, boot/namespace/unique mount lifetime and row generation. Legacy or mismatched rows require fresh hashing. Named portable observations refresh proven rows, and incoming copies await observation. Native FAT32/exFAT/NTFS decline unsupported promotion and full-scan reuse. Historical candidate enrichment uses independent transactions, bounded decoding, indexed registration order, a shared checksum allowance and early completion. Explicit current pointers keep priority. Other cross-driver precision changes and uncertain revisions remain. Catalog opens now reach verified older backups beyond 128 newer rows. Indexed pages bound registry memory and release their cursor before provider I/O. Malformed rows no longer hide usable copies. Typed FUSE errors now distinguish a missing or retyped file on a verified provider from an unavailable provider, with verified file-backup fallback on native FAT32, exFAT and NTFS3. |
| 6.8 | Partial | A real separate-process FUSE fixture proves an existing handle returns ESTALE after its provider changes while a new open selects a newer valid backup. Replaced file-backup directories and catalog self-mounts are rejected. Lookup-time mount boundaries also reject a catalog file bind-mounted into a backup without recursively opening its server. Mounted images now require an atomically published local mount observation bound to boot/namespace, original image/loop, root identity and a non-reused kernel mount ID; same-root bind replacement, missing/changed provenance, held-file staleness and restoration pass on FAT32/exFAT/NTFS images. Real stalled-provider tests verify three concurrent opens or reads, retryable saturation, independent reads, and responsive listing and stat. A stopped foreign catalog confirms that substituted root and ancestor symlinks refuse without waiting; native root binds and mounted child/manifest binds also refuse. The worker confirms actual unmount before retiring the view. Native tests cover a lost helper response, success with no unmount, and restart after a failed retirement transaction. Real daemon-owner death before and after native unmount now preserves the original interrupted or completed job result and its replay identity. Late native root and ancestor binds now refuse before entering a stopped foreign catalog, including revalidation of an open file. Ordinary late binds remain eligible. A relocated live catalog retains its registration and no-index boundary even when its former path is occupied. An admitted unmount follows its retained parent through a rename. The reproduced delayed-helper replacement race is fixed by journaled hidden-directory and parent reservations retained through actual native helper exit. Real ordinary-user and root control fixtures, daemon-loss descendants, expired dead-FUSE metadata, explicit legacy/prepared recovery and stopped-target checks pass. The broader provider and alias matrices remain open; see the catalog reservation checkpoint. |
| 7.1 | Partial | Core guarded/source and drive tests pass; Old unbound operation records are protected, and atomic idempotent admission/restart/lost-owner fixtures pass. Ordinary-sync cancellation, receipt/baseline rollback, offline publication after worker death, and safe retries with intervening edits pass on FAT32, exFAT, and both NTFS kernel drivers. Receipt-schema migration preserves versions 1–7 and existing progress fields. Other mutation types, interrupted-intent reconciliation and migration cases remain. Native regression tests also stop a worker after the second file is quarantined. A reopened registry restores that file and retains the first deletion's receipt in both directions. |
| 7.2 | Complete | Headless service tests cover operation ownership/restart, actual event loss, reconnect, retained RAM and unresolved conflicts for a future client. Fresh GPT tests pass changed device/disk-sequence/mount paths and cloned-ID suspension on FAT32/exFAT/NTFS3. Fresh same-path remount tests cover identical Drive records and inventory-read failure recovery without file notifications. The extended headless RAM test passes on both kernels and verifies the complete unresolved conflict record plus both variant bytes after daemon restart. Existing real kernel overflow fixtures pass active-copy/idle recovery on FAT32/exFAT/NTFS3/kernel NTFS. See the daemon-lifecycle acceptance checkpoint; other fault/scale gates retain their scope. |
| 7.3 | Partial | Commit `6b876b69` supplies a disposable KVM guest. Real FAT32/exFAT/NTFS format/write/unmount/remount probes pass without host mount privileges or attached media; failed-command and timeout probes are rejected. Eight application tests per filesystem now pass: union/conflicts, deletion policy, versioned file backups/manifests/timestamps, catalog exclusion versus full backup/sync inclusion, case/name handling, and applicable NTFS-stream/FAT32-size checks. The filesystem matrix uses whole-volume loop files with filesystem-UUID fallback; partitioned-device image/flush lifecycles also pass on FAT32/exFAT/NTFS. Native RAM writeback additionally covers full and kernel-read-only sources on all three formats. The owned USB fixture also verifies actual mid-write transport removal/replug, native I/O failure, offline RAM/export/restart and staging recovery on all three kernel drivers. The 7.3.6 kernel ntfs driver also passes native writeback, sync, crash recovery, filename and catalog checks. Remaining mount-option and interruption cases remain. |
| 7.4 | Partial | Real FUSE, Btrfs, authorized partition-image/loop-provider and temporary read-only file-collection tests pass. Owned USB removal and return during an authorized image copy pass on FAT32/exFAT/NTFS3. Real FUSE checks also cover stalled-provider admission, metadata responsiveness, an independent provider read and completed requests after resumption. Other interruption boundaries and capability-failure matrices remain. |
| 7.5 | Complete | Dark and light private compositor runs pass the full portable-drive workflow, including browsing RAM after removing the open source, backup review, catalog exclusions and preserved reconnect conflicts. Focused runs verify catalog redaction, filesystem-UUID identity across restart, RAM-copy admission limits, offline browsing and writeback after abrupt daemon restart, and live file and partition-image backup progress and cancellation in Jobs followed by a verified retry. The image scenario also covers a remount warning when UDisks chooses a different exFAT driver. The current full light run passes 56 observations. The final dark run passes 58 observations after correcting viewport/OCR checks and waiting for completed conflict preservation; both variants have verified bytes on both sides. See the full-workflow checkpoint. |
| 7.6 | Partial | Million-file, delta, sparse-active-backup, bounded guest memory and tmpfs byte/inode exhaustion, and acknowledged data/namespace/metadata edits across daemon death pass. A 10 TiB sparse RAM entry is rejected before hashing. Actual repeated kernel overflow and subsequent prompt nested edits pass on native FAT32/exFAT/NTFS. Simultaneous copy requests respect reservations across separate tmpfs filesystems and their bind aliases. Live RAM helper loss after acknowledged writes now passes on both installed kernels, including independent sync, offline recovery/export and reconnect conflicts. Unconfirmed-effect checks and combined pressure/scale reporting remain. |
| 7.7 | Partial | The required root cargo fmt --check passes on the current tree. The earlier --all invocation additionally included vendored dependencies. Changed Rust files also pass scoped formatting. With the bundled video helper configured, all 4,044 workspace unit and integration tests passed across 36 targets and 231 were ignored. A separate run passed all 20 doctests. The current full workspace now passes strict all-target Clippy with -D warnings and no command-line lint allowance. The file-manager-specific check also remains green. Current changes introduce no clone groups or dependency cycles. Final verification follows the remaining feature work. |

## Descriptor-bound image cleanup checkpoint

Image controls now persist a bounded local `image-loop` attachment alongside the
backup. It binds the original image/storage identity, UDisks object, pinned device
node's non-reused mount lifetime and namespace/boot, kernel disk sequence and
exact regular-file backing device/inode. UDisks `OpenDevice("r")` supplies the
owned descriptor; node class/identity are checked before admission. This metadata
never enters the removable filesystem or the image payload. Existing backup and
catalog formats remain unchanged.

Native mount and cleanup retain that descriptor through their actual effects.
Cleanup revalidates the attachment and uses `LOOP_CLR_FD` on the owned descriptor,
not a recycled object pathname. The shared device admission module owns the
existing `BLKGETDISKSEQ` primitive used by both imaging and loop validation. The
Linux UAPI layout is explicit and tested; a regular file cannot supply loop or
disk-sequence facts. Pure status checks refuse changed generations, backing
objects, offsets, size limits, block-backed images and writable mappings.
Implementation sources checked for this decision are the
[Linux 6.18 loop driver](https://github.com/torvalds/linux/blob/v6.18/drivers/block/loop.c)
and [UDisks OpenDevice API](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.Block.html#gdbus-method-org-freedesktop-UDisks2-Block.OpenDevice).

An already unmounted filesystem no longer prevents retrying a recorded partial
cleanup. Current namespace mount inventory determines whether a live view needs
validation/unmount first. An unbound device with an advanced generation proves
the old attachment ended, permitting local metadata retirement without a native
mutation. A rebound device is refused. Legacy ready records can be adopted only
through their current observed read-only filesystem, matching loop backing and
device number. Unknown or stale legacy records remain protected.

Other raw-device readers can defer kernel retirement. That outcome retains its
journal and no-index boundary instead of claiming completed cleanup. After the
reader closes, explicit Unmount image can finish the local retirement. Actual
native detach remains complete when the final registry transaction fails, with
a warning; a later retry reconciles its recorded attachment. Final retirement
atomically removes the attachment and mount observation and updates the backup.
Retention protects even an undecodable orphan attachment. The worker additionally
compares its exact admitted backup header before entering native authority.

Accepted UDisks authority calls now use zbus's default no-method-deadline behavior.
The previous explicit two-minute timer could discard a late loop-creation reply.
Local SDK inspection confirms that an absent timeout awaits the method result;
connection/service failures still retain uncertainty. This is not evidence for
the separate desktop password-agent acceptance gate.

The ordinary backend passes 261 tests, with 115 opt-in cases ignored, in
`/tmp/portable-drive-image-loop-backend-final-v3.log`. The changed-input trigger
replaces the artifact atomically with journal admission and proves zero authority
calls, untouched bytes and retained exclusions. Affected backend/Files/CLI/daemon
all-target Clippy and full runtime builds pass in
`/tmp/portable-drive-image-loop-clippy-final-v3.log` and
`/tmp/portable-drive-image-loop-build-v3.log`.

The isolated authority probe proves that an unprivileged child can retire
an explicitly inherited authorized read-only loop descriptor. A second reader
defers retirement until last close; unbound generation observation then succeeds.
The native service fixture covers legacy adoption, failed unmount recording,
failed final retirement recording, a held raw-device reader and a reused loop
number. Reuse leaves the foreign loop and its bytes intact; cleanup can finish
after that owned foreign fixture is detached. Every held case keeps configuration
and independent sync live, retains shutdown ownership and verifies image bytes.
Restoring the old unconditional mount-evidence gate fails each source format at
the intended retry in
`/tmp/portable-drive-image-loop-before-vm-partial/report.json`; this negative
control is not accepted as a passing run.

The broader pre-final-refactor lifecycle run passes 51 tests across real
FAT32/exFAT/NTFS in
`/tmp/portable-drive-image-loop-v2-vm-lifecycle/report.json`. The additional Btrfs
subvolume destination run passes nine test invocations (24 native stage/fault
scenarios across the three source formats) in
`/tmp/portable-drive-image-loop-v2-vm-btrfs/report.json`. Both exit successfully
without timing out. The VM runner's opt-in `--btrfs` includes matching guest
modules; `vm_images.sh --btrfs-destination` creates only a guest-owned loop image
and subvolume. Existing default guest fixtures retain their original setup.

After final native-stage flattening and the shared counter fixture cleanup,
the exact current source passes 12 native test invocations with ordinary backup
destinations and nine with the Btrfs subvolume destination in
`/tmp/portable-drive-image-loop-final-vm-native/report.json` and
`/tmp/portable-drive-image-loop-final-vm-btrfs/report.json`. Both reports confirm
successful exits, no timeout and passing results for every source format. These
final runs include all descriptor probes, retained/cancelled native stages,
partial/reused attachment cases and ordinary-destination image/provider checks.
Changed-source rustfmt, Python compilation, shell syntax and whitespace checks
also pass. No host raw device, privileged mount or system service is used.

The architecture check reports no new production hotspot, clone group or cycle.
Local growth is 685 NLOC, 26 net functions and 161 aggregate CCN; average/max CCN,
duplication and cycles remain 3.50/274, 6.94% and 144. The combined native scenario
driver remains test-only CCN 21 after separating fault preparation and recovery
resources; it exercises three effect stages and five interruption/reuse cases.
An initially duplicated counter fixture now shares one authority owner, and the
UAPI/probe share the production loop implementation. The tool still classifies
the larger native test as REGRESSION; the original-baseline gate remains open at
32 net clone groups and one net cycle. Reports:
`.fitness/portable-drives-image-loop-local-final.json` and
`.fitness/portable-drives-image-loop-branch-final.json`.

This checkpoint did not complete the plan. The following reboot checkpoint adds
known-host old-boot evidence. Unidentified current-boot loop setup, legacy partial
mappings without a live view, uncertain host/node contexts and the broader
mounted-provider lifetime matrix still need their original evidence.
Automatic recovery does not replay native mutations or silently delete an
unidentified mapping. Other incomplete rows above retain their original scope.

## Retained image-control checkpoint

Image mount/unmount now uses the existing exclusive backup-worker admission.
The coordinator installs optional indexing's literal-root exclusion before any
UDisks effect can begin. A bounded local journal binds the operation, original
image identity and checkpoint. Repeated configuration cannot bypass that barrier
while an older policy observer is held, and stale observations cannot relax it.
Unrelated configuration and enrolled reconciliation retain their own workers.
Shutdown retains the accepted task and singleton through actual worker exit.

Known loop setup is compensated on cancellation before mount admission. Ready
mount and retired-loop effects keep successful results even when auxiliary
checkpoint writes fail. Mount observation and backup publication remain atomic;
explicit unmount requires current read-only mount-lifetime evidence. Native
authorization/busy refusals prove no effect only at their documented boundaries.
Uncertain native replies retain the journal, optional-indexing barrier, backup
retention protection and recovery notice. Recovery clears only matching,
provable Prepared/NoEffect/Ready/Retired evidence and never replays a UDisks call.
Filesystem proof runs before the short SQLite comparison/removal transaction.

First image-control admission atomically advances the local registry to version
3. Saved catalog databases remain version 2. An explicitly retained old helper
refuses a real saved catalog through the version-3 registry before mounting;
the check uses only an owned empty target. Its first two fixture attempts were
invalid (invalid catalog ID, then no lease file) and supply no compatibility
evidence. The corrected final check passes in
`/tmp/portable-drive-image-controls-legacy-helper-final.log`.

The backend passes 258 tests with 112 opt-in cases ignored in
`/tmp/portable-drive-image-controls-backend-final.log`. Five ordinary admission
tests cover held authorization, independent sync, cancellation/actual-exit
shutdown, changed ownership, uncertain outcomes, repeated policy publication,
failed exclusion installation, interrupted pre-effect admission and receipt-fault
recovery. Removing the new repeated-barrier protection makes the focused test
fail at its intended assertion in
`/tmp/portable-drive-image-controls-policy-barrier-before.log`; restored code
passes. Retention also protects a version referenced by an undecodable journal
even when no loop object was saved.

The disposable LTS guest passes 45 lifecycle tests across FAT32/exFAT/NTFS in
`/tmp/portable-drive-image-controls-v2-vm-lifecycle/report.json`, with successful
exit and no timeout. Each format exercises real retained LoopOwned, Ready and
Retiring gates: independent configuration and sync complete, cancellation keeps
actual effects, and shutdown waits for the held native owner. Ready's failed
journal removal leaves the completed read-only mount protected; restart validates
and clears its receipt without replaying LoopSetup, then explicit unmount works.
Separate native cases inject Ready/Retired checkpoint-write faults, refuse an
actually busy image unmount, verify exact image bytes and exercise catalog
providers through mounted images. The first guest run fails the new fixture's
second stage because UDisks restored its source at a different path. It is not
accepted evidence. The corrected fixture selects current inventory for each
stage and resets the conventional guest mount between independent tests.

Affected backend/Files/CLI/daemon all-target Clippy and the full runtime build
pass in `/tmp/portable-drive-image-controls-clippy-final.log` and
`/tmp/portable-drive-image-controls-build.log`; the acceptance fixture rebuild
also succeeds. Changed-source rustfmt and diff whitespace checks pass. Privileged
partition and UDisks operations remain confined to the disposable guest.

The private Files light-theme acceptance flow passes all 51 observations in
`/tmp/portable-drive-image-controls-v1-ui-light/report.json`. The offline catalog
and conflict-review screenshots were inspected: the excluded folder remains
visibly Not catalogued, and the persistent conflict shows both preserved variants
alongside separate drive-confirmation and RAM-export status.

The broader source-filesystem regression also passes on FAT32/exFAT/NTFS in
`/tmp/portable-drive-image-controls-v1-vm-filesystems/report.json`: 225 main tests
plus nine owned-process probes, 234 raw passing counts, no failures or timeout,
and successful results for each format. It retains the existing catalog, startup,
RAM recovery, partition/bulk/preference/configuration preparation, watch/overflow,
managed-policy, sync preparation, population and native filesystem checks, and
adds the ordinary image-admission and uncertain-journal retention cases. These
ordinary image cases repeat coordinator policy/lifecycle checks; actual UDisks
effects are covered by the separate partitioned lifecycle guest above.

The combined native mount/retirement functions initially had CCN 28/21 and the
journal constructor CCN 25. Separating native effect stages from atomic journal
admission removes all new production hotspots. Native calls share the existing
connection policy and one UDisks proxy constructor; completion-warning handling
has one owner. Local comparison still reports REGRESSION: 1,203 NLOC, 34 net
functions, 200 aggregate CCN and three net clone groups. Average CCN changes from
3.49 to 3.50; maximum CCN and dependency cycles stay 274/144, duplication falls
from 6.95% to 6.94%. The six-scenario held-control test remains a test-only CCN-19
finding. Targeted clone inspection shows fixture invocations of the existing
image writer and short lifecycle assertions; no second image implementation was
added. Original-baseline review remains open at 32 net clone groups and one net
cycle. Reports: `.fitness/portable-drives-image-controls-local-final.json` and
`.fitness/portable-drives-image-controls-branch-final.json`.

This checkpoint does not complete the plan. Unknown LoopSetup outcomes, old or
partial loop mappings and loop-object reuse still need stronger loop-lifetime
recovery; uncertain cases remain protected rather than being replayed or deleted.
The broader provider, ordinary-root, measurement, retention and interruption
matrices retain their original scope in items 1.5/1.6/5.6/6.8 and the rows above.

## Retained catalog mount controls checkpoint

Catalog mountpoint creation, helper readiness, `fusermount3`, child retirement
and startup cleanup now use one retained catalog-control worker. The coordinator
keeps one accepted task until actual delivery, transfers any ready server before
finishing its operation and serializes controls with metadata maintenance. The
worker pool outlives transferred servers. Existing independent reconciliation
workers and controls remain usable. A mount/unmount that actually completes is
reported complete even if cancellation arrived after its effect began.

Ready helpers survive changed-header or mount-publication failures under explicit
ownership. Mount observation and the catalog header publish in one transaction,
after comparing the exact saved header. Explicit unmount can retire a ready
server when the failed transaction saved no mount path. Unmount validates the
observed catalog source/type and recorded mount ID, refuses foreign/changed
ownership and atomically retires the mount registration with the latest header.
Child kill/wait remains on the worker, including shutdown after a busy failure;
failed cleanup retains its mount boundary. Normal accepted controls enter the
running state and retain their durable result.

Startup uses bounded saved-key pages, skips at most 32 inactive records per pass
and never probes a saved target on the coordinator. Namespace inventory can find
an owned orphan at its expected target even when no mount path was published.
Unexpected legacy paths and unknown/changed mounts remain protected for explicit
repair. Malformed key-page errors stop that automatic pass without a repeated
no-progress loop. The registry fixture places a retained registration after
2,202 inactive catalogs and beyond the status window; cleanup retires both saved
observations while configuration remains usable.

Nine owned-process cases pass for held mount readiness, mount-time shutdown,
changed headers, publication faults, held unmount cancellation/shutdown, normal
startup cleanup, startup shutdown and an unpublished orphan. Settings and an
actual independent pair complete during the held commands. The publication cases
prove that the ready mount still exists after failure, then unmount and remount
successfully. The same gate fails against `f2a8f31c` on the configuration two-second
responsiveness assertion: `/tmp/portable-drive-catalog-controls-before.log`.
The positive native run is `/tmp/portable-drive-catalog-controls-native-v2-catalog.log`.
It also stops an actual owned FUSE mountpoint parent, observes the blocked catalog
worker syscall and proves controls, independent sync and retained cancellation/
shutdown ownership before resuming it. The shared RAM recovery fixture passes
again in `/tmp/portable-drive-catalog-controls-native-v2-ram.log` after extracting
the common bounded test-child wait into its existing owner.

The backend passes 252 tests with 110 opt-in fixtures ignored; affected all-target
Clippy and the runtime build pass in
`/tmp/portable-drive-catalog-controls-backend-final.log`,
`/tmp/portable-drive-catalog-controls-clippy.log` and
`/tmp/portable-drive-catalog-controls-build.log` (backend/Files/CLI binaries).
Daemon all-target Clippy and its full debug build also pass in
`/tmp/portable-drive-catalog-controls-daemon-clippy.log` and
`/tmp/portable-drive-catalog-controls-daemon-build.log`. The cold daemon build
completed in 20m40s; its retained process was polled through actual successful exit.
Native guest catalog cases use
the shared disposable-source fixture also used by retention, capturing real
FAT32/exFAT/NTFS source metadata while retaining the owned command gates.

Final acceptance passes 207 main cases plus nine owned-process probes (216 raw
passing counts) across FAT32/exFAT/NTFS in
`/tmp/portable-drive-catalog-controls-v1-vm-filesystems/report.json`. Each profile
includes the nine command cases, the actual stopped mountpoint and beyond-page
startup retirement alongside the existing RAM, partition, scheduling, watch,
configuration/preference, managed-view and event-loss checks. The separate image/
provider/maintenance run passes 42 cases in
`/tmp/portable-drive-catalog-controls-v1-vm-lifecycle/report.json`. Both guests exit
successfully without timing out. The complete private light UI flow passes all
51 observations in `/tmp/portable-drive-catalog-controls-v1-ui-light/report.json`;
offline-catalog and conflict-review screenshots were inspected. Changed-source
rustfmt and diff whitespace checks pass. Host native tests use only owned,
unprivileged FUSE mounts; privileged partition/image work stays in the guest.

The initial combined mount/unmount functions had CCN 24/21. Separating guarded
target creation, server readiness, atomic publication, native unmount and atomic
registry retirement removes both production hotspots without moving away checks
or adding another implementation. Startup `recover` falls from CCN 20 to 12.
The local comparison still reports REGRESSION: 671 NLOC, 27 net functions,
115 aggregate CCN and three net clone groups. Average/max CCN (3.49/274),
duplication (6.95%) and cycles (144) are unchanged. The nine-case native dispatcher
remains a test-only CCN-16 finding; short fixture assertions overlap other native
ownership tests. Source selection and subprocess waiting share their existing
fixture owners. No dependency or storage-format change is added. The branch-wide
gate remains open at 29 net clone groups and one net cycle above the original
baseline. Local report:
`.fitness/portable-drives-catalog-mounts-local-final.json`.

The following image-control checkpoint addresses retained mount controls and
unknown-location indexing coverage. Metadata-measurement admission, remaining
ordinary-root validation, loop-owner recovery and broader retention responsiveness
still need their original gates. Neither checkpoint completes item 1.5 or the full
plan.

## Retained RAM startup and initial discovery checkpoint

Initial discovery now uses the existing retained status worker and reports
`Checking mounted drives` until its first observation completes. RAM allocation
cleanup and saved-image recovery use the existing one-slot RAM preparation pool.
The coordinator visits saved keys in bounded pages, skips at most 32 legacy
non-image rows per pass and holds the selected drive while its view recovers.
No new helper process mechanism, disk format or source-media metadata is added.
The existing per-image identity/fsck/mount path is shared with explicit recovery.

Recovery adopts an actually started server before considering cancellation,
shutdown or stale inputs. Shutdown drains the pending worker, retires its adopted
server and leaves unvisited sessions durable for the next start. Recovered root
pins are handed directly to watch registration; the coordinator does not reopen
the recovered filesystem. Missing sync enrollment does not prevent recovering a
retained image for browsing, but no enrollment/writeback is invented. Uncertain
optional catalog metadata still fails closed for indexing and mutations without
preventing this view-only recovery.

Moving cleanup off startup exposed a protection interval: unpublished allocation
paths now participate in the existing private-backing checks until their journal
is retired. Cleanup validates the registry key and refuses any backing referenced
by a published RAM session, including another session ID or the same stored
directory/image identity. The native cleanup fixture verifies the published edit
survives both the cross-ID and original same-ID refusal.

Controlled startup tests keep settings and an independent union/sync usable while
initial inventory is held. A second gate releases inventory while fresh enrollment
preparation remains held. The first implementation invalidated that preparation
with the initial status epoch and failed with `Enrollment inputs changed`:
`/tmp/portable-drive-startup-initial-epoch-before.log`. The first observation now
establishes status without invalidating independently verified preparation; later
changed observations still invalidate caches, and preparation retains its own
source, mount-signature, metadata and managed-storage checks. Both that case and
shutdown while inventory is held pass. The original synchronous startup also
fails the pending-status assertion in
`/tmp/portable-drive-startup-discovery-before.log`.

The owned e2fsck gate now covers normal startup recovery, held shutdown, missing
enrollment and uncertain optional catalog metadata, alongside the six explicit
recovery/export cases. Controls remain usable; independent sync completes except
in the deliberately fail-closed policy case. After helper retirement each saved
image is reopened independently and its original bytes verified. The host native
probe passes in `/tmp/portable-drive-startup-ram-native-v1.log`; the separate native
allocation test passes in `/tmp/portable-drive-startup-allocation-native.log`.
The backend passes 251 tests with 107 opt-in fixtures ignored; affected all-target
Clippy and the runtime build pass in `/tmp/portable-drive-startup-backend-final.log`,
`/tmp/portable-drive-startup-clippy.log` and `/tmp/portable-drive-startup-build.log`.

The initial combined native run is retained as failed evidence:
`/tmp/portable-drive-startup-v1-vm-filesystems/report.json`. It exposed the enrollment
race above in the preference fixture on FAT32/NTFS; the new deterministic gate
reproduced it before the fix. Its successful subset is not counted as full
acceptance.

The final filesystem run passes 198 main cases plus six owned-process probes
(204 raw passing counts) across FAT32/exFAT/NTFS in
`/tmp/portable-drive-startup-v2-vm-filesystems/report.json`. It includes the startup
tests and unpublished-allocation cleanup on every format, all ten gated RAM
recovery scenarios, and the preceding partition, bulk, preference, configuration,
watch, managed-root, source-scope and event-loss gates. The image/provider and
maintenance run passes 42 cases across the same formats in
`/tmp/portable-drive-startup-v2-vm-lifecycle/report.json`.
The bounded-tmpfs guest passes five main RAM cases, including pressure refusal,
backing-store exhaustion/restart, abrupt death with an open unflushed file,
thirteen namespace/metadata edits and immutable-flag recovery with refused
truncation: `/tmp/portable-drive-startup-v2-vm-ram/report.json`.
All guests report success without timing out. The complete private light UI flow
passes 51 observations in `/tmp/portable-drive-startup-v2-ui-light/report.json`,
covering RAM writeback, sync enrollment, lazy backup/image review, exclusions,
offline catalog browsing and preserved-conflict review. Offline-catalog and
conflict-review screenshots were inspected. Changed-source rustfmt and diff
whitespace checks pass. No host mount/elevation or attached-media operation was used.

Against `pre-retained-startup-recovery`, architecture reports REGRESSION:
536 additional NLOC, twelve net functions, 84 aggregate CCN and three net clone
groups. Average CCN (3.49), maximum (274), duplication (6.95%) and cycle count
(144) are unchanged. The RAM recovery primitive and native fixture setup are
shared with explicit recovery; no second mount/fsck implementation was added.
Remaining reported similarities are direct production-constructor fixtures,
helper-transfer completion adapters and short native assertions. A generic
adapter would hide their distinct ownership/error contracts. Lizard adds no
local CCN-threshold finding; Valknut flags the existing explicit-access admission
and allocation-cleanup functions after their new recovery/alias safety gates.
Those checks enforce separate admission and published-data boundaries.
The full branch remains REGRESSION: 26 net clone groups and one net cycle above
the original baseline, with duplication down from 7.30% to 6.95% and average
CCN up from 3.44 to 3.49. Broader architecture cleanup remains open. Reports:
`.fitness/portable-drives-startup-recovery-local.json` and
`.fitness/portable-drives-startup-recovery-branch-final.json`.

Catalog startup mount cleanup still performs synchronous filesystem work.
Measurement, catalog/image mount controls, retention and configured ordinary-root
validation retain their remaining responsiveness gates. This checkpoint does not
complete item 1.5 or the original goal.

## Retained partition preparation checkpoint

Eject, image and read-only collection now prepare on the existing one-slot
`drive-partition` pool. Scheduling returns a fresh complete selected-drive
observation even for unmounted partitions; preparation refuses changes before
pinning rather than selecting a replacement. Fresh inventory, metadata-only raw
device pins, reviewed/source roots, destination creation/space checks and
pre-unmount sync-plan roots all leave the coordinator. The final post-flush device
check also runs on that worker. Existing unmount authorization, watch retirement,
raw-read authorization and compensation remain retained phases on the same pool.

Preparation captures guarded reconciliation inputs rather than duplicating sync
root policy. The source region and reviewed destination retain their scheduling
claims through actual exit. A preparing backup holds the existing exclusive
backup/maintenance admission. On delivery the owner checks the settings revision,
managed and enrolled-root geometry, selected RAM ownership, mount signature and
observation epoch before checking the complete prepared claims. Failure,
cancellation or shutdown starts neither flushing nor unmount. Created destination
directories are retained. A reviewed remember continuation retains the original
prepared device and root ownership through preference saving and capacity waits.
Shutdown drains preparation before watch/RAM helper retirement.

The old pre-unmount and automatic paths silently used only 1,000 saved pairs.
Both now use the existing retained paged registry visitor. A regression fixture
places 1,101 paused legacy records ahead of an older active pair in status order.
An independent older pair still syncs while preparation is held; local edits in
the selected older pair are flushed before the owned unmount. Paused normal pairs
remain skipped and incomplete RAM population still refuses mounted-source unmount.

The backend passes 249 tests (107 opt-in fixtures ignored) in
`/tmp/portable-drive-partition-prepare-backend-final.log`. Held preparation covers
success, cancellation/shutdown, settings changes, new enrollment, changed disk
sequence and the legacy-page case. Fresh inventory for eject/image/read-only
operations never runs on the coordinator. The same check fails on `982c55a8`
with two owner inventory calls:
`/tmp/portable-drive-partition-prepare-before.log`.
A separate injected-error fixture verifies a failed scheduling inventory stops
all three partition requests before destination creation, a partition journal,
unmount or payload work; partition requests now propagate that scheduling failure
rather than using the tolerance retained for lightweight metadata controls.
Nine real stopped-FUSE cases additionally pass for paired local roots during
eject and reviewed image/read-only destinations, with successful preparation,
cancellation/shutdown and stale settings for each. The syscall belongs to the
partition worker; controls and an actual independent sync complete while it is
stopped. Cancellation retains the operation/singleton until the server resumes,
then starts no unmount or payload work. Successful image preparation reaches the
owned authorization refusal; these fixtures never authorize host raw-device I/O.
The initial combined host/native run also exposed the automatic-pair cutoff;
final guest evidence below supersedes its intentionally retained failed log.

Affected all-target Clippy and the runtime build pass in
`/tmp/portable-drive-partition-prepare-clippy-final.log` and
`/tmp/portable-drive-partition-prepare-build.log`. Changed-source rustfmt and diff
checks pass.

The final native-filesystem guest passes 189 main cases plus six owned-process
probes (195 raw passing counts) across FAT32/exFAT/NTFS in
`/tmp/portable-drive-partition-prepare-v3-vm-filesystems/report.json`. The new
partition group runs all six held outcomes and nine stopped-FUSE scenarios on
each source format, alongside the previous scheduling, RAM, watch, backup,
catalog and event-loss checks. The rebuilt source also passes 42 partitioned
image/provider/maintenance cases in
`/tmp/portable-drive-partition-prepare-v2-vm-lifecycle/report.json`, including real
authorized image creation, read-only collection and mounted-state restoration.
Both guests exit successfully without timing out.
The full private light UI flow passes menus, RAM writeback, union enrollment,
lazy backup/image review, subtree exclusions, offline FUSE and preserved-conflict
review in `/tmp/portable-drive-partition-prepare-v2-ui-light/report.json`.
Offline-catalog and conflict-review screenshots were inspected.

The v2 filesystem run also disclosed a timing assumption in the existing
managed-view policy fixture: its total-observer counter included previously
accepted valid inputs after registry changes. The fixture now counts inputs
carrying uncertain metadata, while asserting valid observations actually run.
Temporarily removing the production metadata gate makes that corrected assertion
fail with two uncertain observations:
`/tmp/portable-drive-partition-policy-gate-control.log`. The production gate is
unchanged. The v2 failed report is retained; the v3 filesystem run passes with
this test-only correction. Image lifecycle and UI source are unchanged by it.

The local comparison against `pre-retained-partition-preparation` remains
REGRESSION for the necessary handoff phases and regression fixtures: +588 NLOC,
+20 functions and +99 total CCN. Drive-kind validation, filesystem pinning and
freshness checks have separate responsibilities; no new function exceeds the
threshold. The owner loop now uses one shared preparation-pending predicate.
Valknut separately flags the changed `flush_partition` entity. Lizard measures
it at CCN 13 with four parameters; it reuses the accepted Admission for guarded
reconciliation, durable result publication, whole-filesystem flush and the final
device check. This necessary lifetime boundary is retained, and the wider
architecture gate remains open.
Average/max CCN remain 3.49/274, duplication remains 6.95% and cycles remain 144.
Seven extra clone groups comprise a short admission-error pattern and fixture
observation/suspension/cleanup patterns; no payload algorithm is duplicated.
Report: `.fitness/portable-drives-partition-prepare-local.json`.
The original branch baseline remains REGRESSION, with 23 net clone groups and
cycles 143→144; the full branch architecture gate remains open. Report:
`.fitness/portable-drives-partition-prepare-branch.json`.

Items 1.3, 1.5 and 1.6 stay Partial. Startup recovery, measurement and image/catalog
mount controls, retention, configured ordinary-root safety stalls, broader
interruption/resource/provider acceptance and final workspace/architecture gates
remain open.

## Retained file-backup and catalog preparation checkpoint

File-backup and catalog requests now prepare their source and destination/state
roots on the existing four `drive-scope` workers. Scheduling retains the actual
source pin and optional destination pin, and the returned claims include the
prepared destination. Fresh inventory, review pin validation, guarded destination
creation, managed-storage checks, space admission and final source/mount checks
complete off the coordinator. No extra pool, unbounded queue or second root-opening
path is introduced. Payload work keeps the existing exclusive-backup/configurable
catalog admission and worker-side guarded checks.

The shared configuration input snapshot now supports capture without starting a
settings change. Bulk scheduling retains that snapshot through actual worker exit
and compares current settings/revision, all enrolled-root geometry, managed roots
and mount observations before dispatching. A changed input fails with a retry
message and retains any created directories. Cancellation/shutdown retains the
blocked preparation before discarding its pins and starting no payload work.
The coordinator's early reviewed-backup check is expiry-only. Workers still
validate the original reviewed drive and pinned roots; partition preparation
retains its existing validation while its separate handoff remains unfinished.
The common destination routine now serves both ordinary and partition backups,
replacing the two owner-bound destination methods.

The payload worker repeats the managed-destination guard immediately before
backup recovery, space admission or payload creation. A regression test first
validates the destination, then enrolls it as a paired local folder and confirms
the already prepared worker refuses it without creating payload files or a
completed backup. This retains safety across the asynchronous handoff.

The backend passes 246 tests (106 explicit fixtures ignored) in
`/tmp/portable-drive-bulk-backend-final.log`. Host backup/review/catalog cases assert
zero coordinator inventory calls. On `2a89c373` the same test fails with two owner
calls in the first case: `/tmp/portable-drive-bulk-before.log`.
Two targeted tests, including five stopped-FUSE scenarios, pass in
`/tmp/portable-drive-bulk-native-v2.log`. They cover direct-destination cancellation,
reviewed-source success, reviewed-source cancellation/shutdown, stale configuration
and catalog-source success. The blocked syscall belongs to `drive-scope`; controls
finish while it waits. All reviewed-source/catalog cases additionally confirm an
independent sync. Cancelled/stale jobs publish no backup or payload. A direct FUSE
destination uses cancellation before copying: successful publication on arbitrary
FUSE destinations without a persistent identity is not proved by this fixture.

Affected all-target Clippy and the runtime build pass in
`/tmp/portable-drive-bulk-clippy-final.log` and
`/tmp/portable-drive-bulk-build.log`. The updated native-filesystem matrix passes
177 main cases plus six owned-process probes (183 raw passing counts) across
FAT32/exFAT/NTFS in `/tmp/portable-drive-bulk-vm-filesystems/report.json`, including
all three new cases on each format and the existing preference, configuration,
watcher, scope, enrollment, RAM, native backup/name and event-loss checks.
The rebuilt source also passes 42 partitioned image/provider/maintenance cases in
`/tmp/portable-drive-bulk-vm-lifecycle/report.json`. Both guests exit successfully
without timing out.
The private light UI acceptance flow passes drive menus, RAM writeback, union
enrollment, lazy file backups, image review, subtree exclusions, offline FUSE and
preserved-conflict review in `/tmp/portable-drive-bulk-ui-light/report.json`.
Offline-catalog and conflict-review screenshots were inspected. Changed-source
rustfmt and diff checks pass.

The local comparison against `pre-retained-bulk-preparation` remains REGRESSION:
+319 NLOC, +7 functions and +47 total CCN. Destination preparation, source
observation and post-delivery fixture checks have distinct responsibilities; no
new function exceeds the threshold. Average/max CCN remain 3.49/274, duplication
remains 6.95% and cycles remain 144. The two extra six-line clones are fixture
observer and suspension/cleanup setup, not duplicate payload algorithms. Shared
error-handling clones flagged in unchanged paths are pre-existing. Report:
`.fitness/portable-drives-bulk-local.json`. The original branch architecture gate
remains open: 16 net clone groups and cycles 143→144 remain in
`.fitness/portable-drives-bulk-branch.json`.

At that checkpoint partition preparation was still open; the later retained
partition checkpoint above covers its handoff. Items 1.3, 1.5 and 1.6 stay Partial.
Startup recovery, measurement/mount preparation, retention, broader interruption/
resource/provider acceptance and final workspace/architecture gates remain open.
Configured slow
ordinary backup roots can still delay independent synchronization's managed-root
safety checks; this checkpoint does not remove those validations.

## Retained backup preference checkpoint

Explicit `BackupDirectory` requests and reviewed backups with “remember” now
prepare their destination and save preferences on one bounded `drive-preference`
worker. The worker reuses the guarded core configuration writer; it preserves
comments, unrelated settings and revision checks. Preparation keeps the target
pinned and checks current storage, captured root geometry and mount observations
before saving. A shared settings revision rejects older preparation after a new
choice. The preference worker is independent of configuration reload preparation,
so an older reload stalled on another filesystem cannot prevent a newer choice.
Reload publication waits while an accepted preference save is committing.

Accepted saves retain the worker until actual exit. Cancellation is checked
before writing; once a file save begins, its actual outcome is delivered through
cancellation and shutdown. A known successful file save becomes the runtime
selection even if subsequent SQLite publication fails, with both outcomes in the
error. A file-writer failure reports uncertain installation and keeps the previous
runtime selection; a durability error may occur after replacement. No stronger
file/registry atomicity is claimed.

A successful settings transaction also stores a small local SQLite `preference`
receipt keyed by operation ID. Reviewed-backup completion, failure, cancellation
and interruption messages disclose that the setting was saved. Removable media
receive no service metadata. A crash between the file save and receipt publication
still relies on loading the authoritative configuration file and the generic
interrupted-effects message; per-item crash consistency remains unfinished.

Reviewed bulk and partition continuations retain their original roots/device
source and scheduling claims through preference saving and subsequent capacity
waits. Fresh review validation precedes copying or partition preparation.
Cancellation after saving finishes the backup without starting payload work;
later image-authorization refusal retains the saved preference. Successful file
backup, image refusal, registry-publication faults, restart/replay and malformed
preference tests cover the handoff. Existing preparation outside this preference
handoff still requires the remaining responsiveness work.

The backend passes 244 tests (105 explicit fixtures ignored) in
`/tmp/portable-drive-preference-backend-final.log`. Seven targeted cases including
real stopped-FUSE configuration-file saves, independent synchronization,
cancellation/shutdown and four concurrent reload outcomes pass in
`/tmp/portable-drive-preference-targeted-final.log`. Both explicit and remembered
saves wait on `drive-preference`, then report the installed preference after
cancellation. The remembered continuation copies no payload. Against `f887817d`,
the same stopped-file control times out after 15 seconds:
`/tmp/portable-drive-preference-before.log`.

Affected all-target Clippy and the runtime build pass in
`/tmp/portable-drive-preference-clippy-final.log` and
`/tmp/portable-drive-preference-build.log`. The updated native-filesystem matrix
passes 168 main cases plus six owned-process probes (174 raw passing counts)
across FAT32/exFAT/NTFS in
`/tmp/portable-drive-preference-vm-filesystems/report.json`. This includes all
three new preference cases on each format and reruns configuration, watcher,
scope, enrollment, RAM, native backup/name and event-loss checks. The guest exits
successfully without timing out.
The rebuilt source also passes 42 partitioned image/provider/maintenance cases
in `/tmp/portable-drive-preference-vm-lifecycle/report.json`, including authorized
image success, read-only collection, mounted-state restoration and real catalog
reads through images. That guest also exits successfully without timing out.
The full private light UI flow passes drive menus, RAM writeback, union
enrollment, lazy file backup, image review, subtree exclusions, offline catalog
reads and preserved conflicts in
`/tmp/portable-drive-preference-ui-light/report.json`. Reconnected-catalog and
conflict-review screenshots were inspected. Changed-source rustfmt and diff checks
pass. These are checkpoint checks; the final workspace gates remain open.

The local comparison against `pre-retained-drive-preferences` remains REGRESSION:
+694 NLOC, +23 functions and +111 total CCN. Destination selection and validation
are distinct phases, and partition flushing is separated from owner admission;
no new function exceeds the threshold. The prior partition-admission hotspot
falls from 22 to 8. Average/max CCN remain 3.49/274. Duplication falls 6.96%→6.95%,
with two additional short clones: shared inputs-error handling in the two settings
admission paths and a fixture-service constructor. They contain no duplicate
payload algorithm; adding a generic wrapper solely for these small call sites
would obscure ownership. Cycles remain 144; reordered pre-existing cycle members
are not new dependencies. Report:
`.fitness/portable-drives-preference-local.json`.

Items 1.3, 1.5 and 1.6 stay Partial. Startup recovery, remaining bulk/partition and
mount preparation, retention, broader interruption/resource acceptance and final
workspace/architecture gates remain open.

## Retained configuration reload checkpoint

`Configure` now prepares its backup destination on one retained `drive-settings`
worker, independent of scheduling probes, RAM setup/access, policy and status
workers. Directory creation, managed-storage validation and final root checking
leave the coordinator free to process controls and unrelated reconciliation.
The target pin survives until publication. A pending reload defers new RAM
allocation; allocation already in progress still defers reload admission, so an
unpublished reservation cannot escape a quota change. Existing RAM writeback and
independent jobs continue. The existing bounded deferred queue is reused.

Delivery checks cancellation/shutdown, the previous configuration, captured root
metadata and the target's mount signature. Final quota validation, metadata
comparison and SQLite settings publication share one transaction; the in-memory
configuration changes only after commit. Failed publication preserves the old
settings and retains any created directories for retry. Cancellation retains
the accepted operation and worker until actual exit. A concurrently completed
explicit preference change wins over the older prepared reload; a new enrollment
also invalidates a prepared destination. Per-pair status/last-success updates do
not invalidate unchanged root geometry, verified by a real independent sync
while configuration preparation is held.

Reloads without a backup destination need only configuration/quota validation.
They do not depend on optional catalog/view metadata or mount observation. A
missing catalog header therefore cannot prevent a basic reload used to repair
settings; optional indexing keeps its existing fail-closed policy. Selecting a
destination still requires the full managed-root/mount checks.

The existing retained, paged RAM-record visitor now also captures sync-pair
records. Configuration snapshots, backup destination guards and enrollment root
comparison cover every saved root, independently of the status-page limit.
The shared enrollment overlap routine now protects backup destinations too,
including missing-root lexical fences and observed managed-FUSE aliases. A
1,101-enrollment regression test protects the oldest folder, then removes that
owned folder and verifies its parent still cannot become a backup destination.
No public protocol, schema or persisted path representation changes.

The real stopped-FUSE fixture checks successful reload, cancellation/shutdown,
a concurrent explicit preference and concurrent enrollment. Settings preparation
waits on `drive-settings`; controls and a confirmed independent sync complete
while the destination remains stopped. A RAM admission queued behind the reload
can still be cancelled without entering that filesystem. The same fixture on
`cb7c8c9c` times out after 15 seconds waiting for a control request while the
coordinator is blocked: `/tmp/portable-drive-settings-before.log`. The updated
four-scenario fixture, uncertain-view/basic reload, transaction-fault retry and
legacy-root tests pass in `/tmp/portable-drive-settings-targeted-final.log`.

Backend validation passes 242 tests (104 explicit fixtures ignored) in
`/tmp/portable-drive-settings-backend-final.log`. Affected all-target Clippy and
the runtime build pass in `/tmp/portable-drive-settings-clippy-final.log` and
`/tmp/portable-drive-settings-build.log`. The native-filesystem matrix passes
159 main cases plus six owned-process probes (165 raw passing counts) across
FAT32/exFAT/NTFS in
`/tmp/portable-drive-settings-vm-filesystems/report.json`; configuration cases use
owned stopped-FUSE destinations and fixture pairs. This also reruns watch,
scope, enrollment, RAM, native sync/backup/name and event-loss checks. The only
subsequent source change collapses an equivalent conditional for Clippy. The
rebuilt source additionally passes 42 partitioned-drive lifecycle/provider/
maintenance cases in `/tmp/portable-drive-settings-vm-lifecycle/report.json`.
Both guests exit successfully without timing out.
The full private light acceptance flow passes drive menus, RAM writeback, union
enrollment, lazy file backups, image review, subtree exclusions, offline catalog
browsing and preserved conflicts in
`/tmp/portable-drive-settings-ui-light/report.json`. Offline-catalog and conflict
review screenshots were inspected. Changed-source rustfmt and diff checks pass.

The local `pre-drive-settings-preparation` comparison remains REGRESSION for the
necessary preparation/publication phases and fixtures: +451 NLOC, +16 functions
and +61 total CCN. Snapshot validation and transactional publication have distinct
methods, eliminating the draft's new hotspot. No new function exceeds the
threshold; the existing owner loop increases 26→27 for pending-settings polling.
Average/max CCN stay 3.49/274, duplication stays 6.96%, clone groups stay 4,301 and
cycles stay 144. The original branch baseline remains REGRESSION, including
twelve net clone groups and cycles 143→144. Reports:
`.fitness/portable-drives-settings-local.json` and
`.fitness/portable-drives-settings-branch.json`.

This checkpoint finished filesystem preparation for explicit configuration
reloads. Explicit backup-directory saves and the reviewed-backup “remember”
handoff were still on the coordinator then; the later retained backup preference
checkpoint above covers that work. Startup recovery, remaining bulk/partition/
mount preparation, broader interruption/resource acceptance and final workspace/
architecture gates remain open. Items 1.3, 1.5 and 1.6 stay Partial.

## Retained watch registration and traversal checkpoint

Watch registration, directory enumeration, file-type observation and root/frame
validation now execute on four retained `drive-watch` workers. A directory reader
is created, traversed and closed on its worker; no reader/continuation is returned
to the coordinator. Registration acknowledges its descriptor before traversal
finishes, so existing directory events remain routable while a large directory
is scanned. One enrolled tree occupies at most one slot, leaving independent
roots eligible. Pending registrations receive the existing 20 ms preparation
poll cadence rather than an additional idle interval per directory.

The coordinator drains the shared nonblocking inotify descriptor and treats names
as hints. It does not reopen/validate the content root when processing an event.
Registration and reconciliation repeat their guarded checks on workers. A kernel
descriptor can represent several bind aliases of the same inode; its location
list emits each observed spelling, and retiring one spelling preserves the
remaining registration. Create/move/delete directory events retire obsolete
subtree observations before replacement admission. A moved directory and a new
directory under its old name both retain their nested notifications.

Registration serials and instance epochs reject results after retirement/rebuild.
A late unclaimed current-instance acknowledgement invalidates coverage rather
than claiming a possibly reused descriptor. Root watches waiting for admission
survive overflow rebuild, while cancelled roots cannot be resurrected by old
acknowledgements/inventories. Rebuild replaces the current instance; up to four
retired worker-owned descriptor instances can remain until those workers exit.
The existing 8,192-address / 16 MiB / depth-256 admission limits and 4,096-path /
1 MiB event batches remain. Each of four directory inventories additionally has
an 8,192-child / 16 MiB result bound; retained registration-address storage and
temporary worker results are separate bounds. Incomplete/quota-limited coverage
keeps the periodic retry/fresh-scan fallback. Named hints retain fresh comparisons,
and full-scan fingerprint reuse is disabled through pending/incomplete coverage,
including a recheck after new watches are queued for a prepared sync plan.

Scope retirement cancels matching work but retains its pins through actual exit.
Partition preparation uses its already captured source scope, retires aliases,
and waits in a metadata-only retirement stage before admitting unmount. It no
longer reopens the source just to construct this retirement scope. Shutdown drains
watch ownership before partition unmount and RAM-helper retirement. These changes
reuse the existing task wrapper, scope projection and directory-frame identity
validator; the public protocol and persisted records are unchanged.

Two owned stopped-FUSE fixtures verify settings and independent writeback, event
draining, new independent-root registration, cancelled pin retention and shutdown
waiting for actual exit. The real daemon reports its blocked syscall on
`drive-watch`, not the coordinator. Against `fdccf90d`, the same directory-event
fixture instead observes the coordinator waiting on FUSE and a settings operation
times out after 15 seconds: `/tmp/portable-drive-watch-before.log`. The updated
fixtures pass in `/tmp/portable-drive-watch-stopped-final.log`.

Backend validation passes 239 tests (103 explicit fixtures ignored) in
`/tmp/portable-drive-watch-backend-final.log`. Affected all-target Clippy and the
runtime build pass in `/tmp/portable-drive-watch-clippy-final.log` and
`/tmp/portable-drive-watch-build.log`. The partitioned-drive run passes 42
lifecycle/provider/maintenance cases across FAT32/exFAT/NTFS, including real flush,
unmount/remount, authorized image backup and read-only image mounting, in
`/tmp/portable-drive-watch-vm-lifecycle/report.json`. That run uses the same
production source before the final shared-descriptor test-only addition.
The final native run passes 147 main cases plus six owned-process probes
(153 raw passing counts) in
`/tmp/portable-drive-watch-vm-filesystems-final/report.json`. It includes actual
queue overflow, quota recovery, shared-descriptor bind aliases, stopped watch
registration, directory replacement, managed-view aliases, RAM preparation and
native sync/backup/name checks on FAT32/exFAT/NTFS. Both guests finish successfully
without timing out. The private light RAM flow passes copy, pending changes,
removal, offline export and reconnect in
`/tmp/portable-drive-watch-ui-light/report.json`; offline and reconnected status
screenshots were inspected. Changed-source formatting and diff checks pass.

The `pre-retained-drive-watches` comparison remains REGRESSION for the necessary
retained registration/retirement mechanism and its fixtures: +439 NLOC, +22
functions and +72 total CCN. Splitting syscall registration from enumeration and
sharing fixture thread discovery/teardown removes the draft's new function
hotspot and clone group. No new function exceeds the complexity threshold; the
existing owner loop increases 25→26 for the pending-watch poll condition. That
condition supplies prompt registration delivery after the filesystem work moves
off the loop. Duplication stays 6.96%, average/max CCN stay 3.49/274, clone groups
stay 4,301 and cycles stay 144. Existing script/vendor cycle member-order changes
do not represent changed source dependencies. The original branch baseline still
reports REGRESSION, including twelve net clone groups and cycles 143→144.
Reports: `.fitness/portable-drives-watch-local.json` and
`.fitness/portable-drives-watch-branch.json`; the final architecture gate remains
open.

The complete responsiveness requirement remains Partial: startup recovery,
configuration/destination checks and remaining bulk/partition/mount controls
still require their handoffs and full matrix. Saturated/pressure and broader
filesystem/device-loss cases and final workspace/architecture gates remain open.
Items 1.5, 2.7 and 7.6 stay Partial.

## Retained RAM access preparation checkpoint

Explicit Synchronize/Flush RAM and Save RAM requests now prepare RAM access on
the existing single retained `drive-ram-setup` worker. Recovery, filesystem
checking, source availability, destination creation and permissions no longer
run in their coordinator request handler. New RAM allocations and recovery share
that worker; no additional helper-creator pool or public/persisted fields were
introduced. Ordinary reconciliation still uses its four preparation/copy slots.

The pending access retains the accepted envelope, cancellation token, partition
and scheduling scopes through actual delivery. Configurations and independent
pairs remain serviceable. Delivery checks the captured enrollment, authority
fields of the RAM session, managed storage and post-recovery mount signature.
Advisory session status/pending/save counters do not authorize access. A newly
recovered helper is adopted before interpreting a later preparation failure,
cancellation or shutdown; its creating worker remains alive until that helper
exits. Shutdown closes admission, drains RAM preparation and then retires sync
jobs/helpers. It does not discard the RAM image on a failed/cancelled export.

The output destination retains its scheduling observation as the last claim,
and preparation repeats that observation before creation. Missing-parent
replacement during recovery is refused. Output children are opened through the
retained base root's existing subtree operation. Preparation and copying share
one root/destination validator, repeating the private-backing, mounted-view and
source-overlap fences before source inventory. Successful export retains the
existing save-only confirmation semantics; failures/cancellation do not advance
the last saved or drive-flushed confirmation.

An owned subprocess fixture interposes only its own `e2fsck` command using a
child-specific PATH. Its held recovery checks settings, another pair's live
writeback and actual-exit cancellation/shutdown ownership. Six scenarios cover
successful offline export, cancellation/shutdown, changed managed storage,
replaced destination ancestry, recovery followed by drive flush and a stopped
FUSE export destination. The last observes `drive-ram-setup` waiting on a real
FUSE request while settings and another pair remain live; cancellation creates
no output tree. Failed/cancelled operations retain the original image contents.
No host settings, services, mount privileges or global process environment are
changed. Run the outer test exactly; `ram_access_owner_probe` is its internal
child, not an independent acceptance case.

The same fixture against `0a65a52d` fails after 15 seconds waiting for a settings
operation while recovery occupies the coordinator:
`/tmp/portable-drive-ram-access-before.log`. The updated six-scenario fixture
passes in about five seconds:
`/tmp/portable-drive-ram-access-recovery-final.log`. Backend validation passes
238 tests (100 explicit fixtures ignored) in
`/tmp/portable-drive-ram-access-backend-final.log`; affected all-target Clippy and
the runtime build pass in `/tmp/portable-drive-ram-access-clippy-final.log` and
`/tmp/portable-drive-ram-access-build.log`.
The disposable native-filesystem run passes 117 main cases and six owned-child
probes (123 raw passing counts) across FAT32/exFAT/NTFS in
`/tmp/portable-drive-ram-access-vm-filesystems/report.json`. This includes the
six-scenario RAM fixture once per format, managed RAM/catalog alias and stopped
server checks, scheduling/root preparation, population, sync/backup/names and
real event-loss recovery. The guest exits successfully without timing out.
The private light RAM flow passes copy, pending changes, removal, offline export
and reconnect in `/tmp/portable-drive-ram-access-ui-light/report.json`. Exported
offline and reconnected status screenshots were inspected: export leaves the
pending drive changes/old confirmation visible; reconnect reaches zero pending
changes with a new drive confirmation. Changed-source rustfmt and diff checks
also pass.

Local architecture baseline `pre-ram-access-worker` remains REGRESSION for the
necessary preparation/ownership checks and fixtures: 552 NLOC, twelve functions
and 92 total CCN added. Recovery and destination preparation have distinct
lifetimes, so their shared outcome retains the helper on partial failure;
existing task delivery, RAM mount/recovery, scope and root mechanisms are reused.
Consolidating export validation reduces `copy` CCN from 17 to 15. No new function
hotspot or clone group remains. Duplication changes 6.97%→6.96%, average/max CCN
remain 3.49/274, clone groups remain 4,301 and cycles remain 144. Cycle reports
that reorder members of unchanged script/vendor cycles are not source changes.
Reports: `.fitness/portable-drives-ram-access-local.json` and
`.fitness/portable-drives-ram-access-branch.json`. The original branch baseline
remains REGRESSION (average CCN 3.44→3.49, twelve net clone groups, cycles
143→144); that final gate is still open.

This completes the explicit RAM request-preparation handoff, not all daemon
filesystem work. Startup recovery, watch registration/traversal, configuration
and other mount/bulk control preparation still require their full responsiveness
matrix. Wider root/mount lifetimes, interruption/recovery acceptance and final
workspace/architecture gates remain open. Items 1.5/1.6 stay Partial.

## Registered RAM mount exclusions checkpoint

Registered RAM views now share catalog views' deny-only mount-table exclusions.
The policy snapshot captures every RAM record through the existing transactional
paged visitor, independently of the 1,000-row status display. A 1,101-record test
proves an older registration remains available to mount classification. Ordinary
unregistered FUSE data sources retain their existing treatment; the mount label
and a registered RAM ID establish an exclusion, never content-access authority.
Publication carries those IDs in its private input and excludes each observed
RAM bind target literally, with the same mount signature as the other rules.
It does not request attributes from the RAM server to publish the exclusion.

Synchronization, enrollment-target, backup-destination and RAM-export guards use
the same observed managed mounts. Their namespace paths cover bind aliases,
including a registered RAM alias remaining after its original mount is removed.
An own-session local RAM root still requires the existing access/identity checks
and remains usable. Other managed boundaries nested in that RAM filesystem keep
their fence: because resolving such paths could itself invoke a stopped server,
the observed managed FUSE superblock and its aliases are treated as an opaque
boundary for that check. This does not give an own-session exception permission
to enter another recorded backup/catalog/session region. Private backing paths
retain their existing checks. Orphan/missing-registration and wider image/root
lifetime cases remain with item 1.6.

The negative control `/tmp/portable-drive-ram-managed-before.log` times out after
15 seconds waiting for a rule to publish while its registered RAM server is
stopped. The corrected owned-server fixture completes in about one second,
publishes a verified policy without the global root exclusion, and synchronizes
an unrelated pair while the server stays stopped. It also checks unregistered
FUSE treatment, own-session access, managed-source/export-target refusal and a
nested foreign boundary. The disposable bind test verifies RAM alias exclusion
and mutation refusal after original-mount removal. Shared policy assertions
retain exact alias exclusion and verified-publication checks while removing the
draft's three new test clones.

Evidence: 238 backend tests pass (98 explicit fixtures ignored) in
`/tmp/portable-drive-ram-managed-backend-final.log`; the stopped-server fixture
passes in `/tmp/portable-drive-ram-managed-stopped.log`. The native run passes
114 main cases across FAT32/exFAT/NTFS, plus three owned-daemon probes (117 raw
test counts), in `/tmp/portable-drive-ram-managed-vm-filesystems/report.json`.
It covers both RAM/catalog origin-loss aliases, stopped registered RAM and
unrelated sync, enrollment/reconciliation admission, RAM population, native
sync/backup/name handling and actual event-loss recovery. The private light RAM
flow passes copy, pending changes, removal, offline export and reconnect in
`/tmp/portable-drive-ram-managed-ui-light/report.json`; its reconnected status
screenshot was inspected. Affected-package all-target Clippy, runtime build,
changed-source rustfmt and diff checks pass.

The local baseline `pre-ram-export-preparation` was captured before discovering
this prerequisite. Its comparison remains REGRESSION for added total CCN, with
216 NLOC, six functions and thirty CCN added. There is no new reported hotspot,
clone group or dependency cycle. Existing RAM decoding, bounded visitation,
root overlap and retained policy publication were reused; neither the public
protocol nor persisted representation gains fields. Reports:
`.fitness/portable-drives-ram-managed-local.json` and
`.fitness/portable-drives-ram-managed-branch.json`.

| Local architecture dimension | Before | After |
| --- | --- | --- |
| Average / maximum CCN | 3.49 / 274 | 3.49 / 274 |
| Duplication | 6.97% | 6.97% |
| Clone groups | 4,300 | 4,300 |
| Dependency cycles | 144 | 144 |

The original-baseline result remains REGRESSION: average CCN 3.44→3.49,
maximum 274 unchanged, duplication 7.30%→6.97%, eleven net clone groups and
cycles 143→144. This is a prerequisite liveness/alias fix; RAM resume/export
directory preparation and helper recovery still require worker handoff, and
watch/configuration/mount-control preparation, the wider lifetime matrix and
final workspace/architecture gates remain open. Items 1.5 and 1.6 stay Partial.

## Retained folder-enrollment preparation checkpoint

Folder enrollment now carries a fresh partition pin from read-only scheduling
into the existing four reconciliation workers. Scheduling also plans the local
destination region without creating it. Accepted preparation reserves both
regions and the drive until actual worker exit; preparing and copying share the
four-slot total. The worker selects the guarded source subtree, checks unchanged
destination scheduling evidence, creates/pins the local directory through the
existing core mechanism, validates managed storage and other enrollment targets,
and captures its local storage identity. The shared Root subtree helper reuses
the existing no-crossing directory walk and retains read-only requirements.

The coordinator publishes the pair only after the completed preparation still
matches managed storage, enrolled target addresses/identities, the observation
epoch and current mount signature. Changed inputs, cancellation or publication
failure cannot start the initial union. Created empty folders are retained when
later validation fails. The write worker repeats other-target overlap checks
until the first successful union, including after a scheduling deferral. Missing
enrolled targets now retain lexical boundaries through the existing managed-root
overlap mechanism. Publication and baseline mechanisms otherwise remain the same.
Preparation polling removes only delivered jobs, keeping other workers' region
reservations visible during admission.

The final-inventory replacement control
`/tmp/portable-drive-enrollment-final-root-before.log` exposed a further gap:
the write worker refused a replaced local directory, but the pair had already
been registered. Shared plan root/managed-storage validation now runs after the
last inventory call before returning preparation, and again before payload
work. The new control verifies the failure leaves no pair, preserves replacement
bytes and installs no source payload. This shared validation also removes the
duplicated write-path checks without changing their behavior.

The negative control `/tmp/portable-drive-enrollment-source-before.log` records
one coordinator inventory call during enrollment. The new zero-call expectation
fails before this change. Controlled cases cover success, cancellation/shutdown,
changed configuration/destination/drive, read-only refusal, forced registry-write
failure, overlapping concurrent enrollment and missing previous targets. While
the intended enrollment worker is held, configuration completes and another
pair resumes and syncs. The fixture pauses the earlier pair before arming its
one-shot gate so an unrelated automatic refresh cannot consume the gate.

Two earlier fixtures waited for the removed owner inventory call or treated a
warmed scope worker as unseen; their obsolete barriers timed out in the initial
backend runs. Queued-Save cancellation assertions now run with all four real
scope probes held: cancellation creates no directory and releases no probe
owner. Warmed workers are tracked independently for each armed phase. The real
FUSE scope fixture now includes enrollment alongside catalog and RAM requests;
the reconciliation fixture exercises both an enrolled-source stall and a new
enrollment destination stall after read-only scheduling has completed.

The first combined guest run failed at another removed enrollment-owner barrier
inside the real-overflow fixture. That failure left the guest's inotify limit
changed and contaminated later cases. The replacement runs a real owned daemon
subprocess with unchanged native drive facts and a one-hour fallback, waits for
initial union, then observes SIGSTOP before producing more than 64 alternating
file events. No daemon thread can drain that queue. SIGCONT allows the original
union/conflict/default-restoration checks; a rule publication observes unchanged
inventory before the later nested edit without running an explicit sync or
refreshing its watches. The child is bounded and killed/reaped on parent failure;
sysctl guards restore original limits. Its internal ignored probe is selected
only by the parent; grouped event-loss runs use `--skip inotify_owner_probe`.
RAM helper suspension and abrupt-daemon fixtures share the existing suspension
and child-cleanup behavior through test_child rather than duplicate it.

Current backend evidence: 237 passed, 96 explicit fixtures ignored in
`/tmp/portable-drive-enrollment-backend-final-roots.log`. Five further controlled
enrollment repetitions pass in `/tmp/portable-drive-enrollment-repeat-0.log`
through `-4.log`. Affected-package all-target Clippy, the runtime build and
changed-source rustfmt checks pass. Final guest evidence is
`/tmp/portable-drive-enrollment-vm-final-roots/report.json`: 99 main cases pass
across FAT32/exFAT/NTFS, with three further owned-daemon child probes (102 raw
passing test-result counts). It includes the final-root replacement case, both
FUSE preparation stalls, three source-scope stalls, RAM handoff/population,
native sync/backup/name handling and real event-loss recovery. The earlier
`/tmp/portable-drive-enrollment-vm-filesystems/report.json` remains a failed
fixture checkpoint; it is superseded rather than treated as passing evidence.
The host preparation/scope fixture logs also pass their selected cases.

Full dark UI acceptance passes in
`/tmp/portable-drive-enrollment-ui-dark/report.json` before the final root guard;
the final build's full light flow passes in
`/tmp/portable-drive-enrollment-ui-final-light/report.json`. Each exercises drive
menus, RAM writeback, UI union enrollment, lazy backups, subtree exclusions,
offline FUSE and preserved conflict review. Union/conflict screenshots were
inspected. The focused light storage/enrollment flow also passes in
`/tmp/portable-drive-enrollment-ui-light/report.json`.

Local architecture remains REGRESSION because the new preparation, publication
and negative-control cases add 490 NLOC, fourteen net functions and sixty total
CCN. `prepare_reconciliation` improves from CCN 23 to 10. `run_with_cancel` grows
19→20 for the initial-target overlap check; extracting validation for actual
reuse after inventory reduces the draft's CCN 23 to 20. New draft test clones
were removed by reusing Held's enrollment operation and dropping obsolete
first-observation gating. The five remaining modified-file clone reports are
all present in the baseline (four service tests and the root/copy fixture).
No new clone group or dependency cycle remains, and no public protocol or
dependency was added.

| Local architecture dimension | Before | After |
| --- | --- | --- |
| Average / maximum CCN | 3.49 / 274 | 3.49 / 274 |
| Duplication | 6.97% | 6.97% |
| Clone groups | 4,300 | 4,300 |
| Dependency cycles | 144 | 144 |

Local report: `.fitness/portable-drives-enrollment-final-roots-local.json`.
Original-baseline report:
`.fitness/portable-drives-enrollment-final-roots-branch.json` remains REGRESSION:
average CCN 3.44→3.49, maximum 274 unchanged, duplication 7.30%→6.97%, clone
groups 4,289→4,300 and cycles 143→144. This checkpoint narrows
1.5 and part of 1.6; the other unfinished rows, including watch registration,
RAM resume/export, configuration/mount controls, remain with the final
workspace/architecture gates.

## Retained RAM source handoff checkpoint

Copy to RAM now retains the source opened by read-only scheduling admission,
instead of reopening it and repeating inventory calls on the coordinator. Both
stable drive IDs and device selectors obtain fresh inventory on the existing
four scope workers. The resulting drive/root observation supplies the exact
scheduling claim checked by dispatch; deferral or a changed observation releases
the pin and retries ordinary admission. Accepted RAM preparation keeps that same
pin on the existing single preparation worker, with the established busy-drive
reservation, cancellation, shutdown and singleton ownership. No new pool or
source-opening mechanism was added.

Before eligibility, RAM availability, managed-root validation, the allocation
journal or source enumeration, the preparation worker rechecks fresh drive
identity and validates the retained root. Root validation follows inventory so
a directory replaced during a slow inventory call cannot pass the earlier
observation. The existing checks after sizing and allocation remain. RAM quota
configuration changes still queue while an accepted allocation owns its settings;
indexing-rule controls and independent pairs continue to run. Broader enrollment,
export/resume, configuration-directory, bulk/partition and mount-control
preparation remain tracked in 1.5.

The negative control `/tmp/portable-drive-ram-source-before.log` records two
coordinator inventory calls during one Copy to RAM request. Its new expectation
of zero calls fails before the change and passes afterward. Controlled held-worker
cases verify independent rule completion and sync, changed drive evidence,
replacement of the source directory during inventory, cancellation, retained
shutdown/singleton ownership, and absence of preflight rows or allocation journals
after refusal. The stopped-FUSE scheduling fixture now covers both catalog capture
and stable-ID Copy to RAM, with observed non-coordinator kernel waits, responsive
configuration, independent writeback and actual-exit shutdown ownership. Shared
one-shot named-worker gating reuses the existing bounded gate in RAM and sync
tests, eliminating the first draft's new test clone.

Validation: 233 backend tests pass (95 explicit fixtures ignored) in
`/tmp/portable-drive-ram-source-backend-final.log`; affected-package all-target
Clippy passes with warnings denied in `/tmp/portable-drive-ram-source-clippy.log`.
The owned native scope run passes all five selected cases, including both stopped
FUSE requests and simultaneous RAM-setup deliveries, in
`/tmp/portable-drive-ram-source-native-scopes.log`. The final guest run passes 75
cases across FAT32/exFAT/NTFS:
`/tmp/portable-drive-ram-source-vm-final/report.json`. It includes direct service
partition-to-RAM population, paused RAM-first edits flushed back to the selected
partition, cancellation/replacement controls, both initial-population recovery
cases, sync and event-loss recovery. The new service fixture reuses TestDrives
rather than duplicating startup. Private light UI acceptance passes RAM setup,
removal, offline export and reconnect, with the reconnected status screenshot
inspected: `/tmp/portable-drive-ram-source-ui-light/report.json`. The runtime
build and changed-source rustfmt checks pass.

The local architecture comparison still reports REGRESSION because total CCN
increased by 11 across the new cases and source handoff. It introduces no new
reported hotspot, clone group or dependency cycle. `start_ram_setup` falls from
CCN 17 to 11 by removing coordinator inventory/root work and its duplicated
admission checks; actual source opening and validation reuse the existing scope
and RAM preparation workers. All four reported service-test clone fragments
were already present in `pre-ram-source-preparation`. The shared named gate and
existing TestDrives fixture remove the two draft test clones without altering
the assertions. Added code is 211 NLOC and four net functions, primarily test
coverage; no new public API or dependency is introduced.

| Local architecture dimension | Before | After |
| --- | --- | --- |
| Average / maximum CCN | 3.49 / 274 | 3.49 / 274 |
| Duplication | 6.98% | 6.97% |
| Clone groups | 4,300 | 4,300 |
| Dependency cycles | 144 | 144 |

Reports: `.fitness/portable-drives-ram-source-local.json` and
`.fitness/portable-drives-ram-source-branch.json`. Against the original baseline,
the unresolved branch result remains REGRESSION: average CCN 3.44→3.49, maximum
274 unchanged, duplication 7.30%→6.97%, eleven net additional clone groups and
cycles 143→144. This checkpoint narrows item 1.5; it does not close the other
audit rows or the final architecture gate.

## Managed catalog/image boundary checkpoint

The previous status-page lookup could miss a mounted legacy catalog or image
header after 1,000 newer history records. Negative controls in
`/tmp/portable-drive-managed-view-before.log` reproduce both the missing legacy
boundary and acceptance of its managed source. The replacement lookup combines
mounted/uncertain catalog and backup headers with all current registrations in a
single transaction. A partial SQLite index avoids decoding or walking ordinary
unmounted history for this lookup; 128-key pages, bounded identifiers, 64 KiB
headers and lossless path decoding are shared with the existing Store mechanisms.
The query-plan test proves index selection after migrating legacy state, and
checks updates, rollback, malformed candidates, deletion and oversized keys.
Header/runtime image-path disagreement retains both deny boundaries. Missing,
oversized, malformed, relative, parent-traversing and NUL-containing registered
paths fail closed. These metadata boundaries never authorize provider reads or
unmounting.

Sync source/target preparation, backup destinations, RAM setup and RAM export
reuse the full view boundary lookup. The RAM setup worker and export worker
repeat the checks before payload enumeration. An export whose already-pinned
destination becomes a managed view is refused before scanning or writing; the
existing cancellation/completed-file and retry/metadata checks remain intact.
Catalog header and registration retirement now share a transaction after both
normal unmount and detection of an external unmount. A forced update failure
proves rollback retains both records, followed by a successful retry.

Policy metadata-capture failures immediately publish a root exclusion through
the retained publication worker. A known metadata error never reaches its
filesystem observer. Rule completion reports the pause; repair and an explicit
retry restore the verified policy while preserving prior offline observations.
Catalog FUSE source labels in the same bounded namespace snapshot provide
additional deny-only boundaries for bind aliases, including after origin loss.
Those literal exclusions bypass FUSE getattr/root probes. The first draft's
17 backend failures exposed disconnected catalog servers already present in the
host namespace; no unknown mount was removed. Avoiding those probes allows
unrelated policy publication to proceed without making the mount label content
authority. Orphan RAM/image aliases and the wider managed-root/lifetime matrix
remain unfinished; plan item 1.6 stays Partial.

Current backend evidence: 231 passed, 94 explicit fixtures ignored in
`/tmp/portable-drive-managed-view-backend-final.log`; affected-package all-target
Clippy passes with warnings denied in
`/tmp/portable-drive-managed-view-clippy.log`. The native filesystem run passes
117 cases across FAT32/exFAT/NTFS in
`/tmp/portable-drive-managed-view-vm-filesystems/report.json`, including real
catalog bind-alias protection after original-mount removal, catalog worker/limit
and publication lifecycle checks, sync and event-loss recovery. The final-build
image/lifecycle run passes another 36 cases, including the managed-view and
atomic-retirement checks on all three formats, real UDisks image mounts, managed
image-root refusal, provider revision checks and live maintenance recovery:
`/tmp/portable-drive-managed-view-vm-lifecycle/report.json`. Private light UI
acceptance passes RAM setup, pending changes, removal, offline export and
reconnect in `/tmp/portable-drive-managed-view-ui-light/report.json`; offline and
reconnected status screenshots were inspected. Changed Rust sources pass
rustfmt checks and the runtime build succeeds. This checkpoint does not close
the remaining audit rows or the branch-wide architecture gate.

Architecture comparison against `pre-managed-view-admission` still reports
REGRESSION. The added admission validation and atomic retirement each add one
fallible step to existing routines: `start_ram_setup` 16→17, export `copy` 16→17,
and `unmount` 17→18. Consolidating retirement into one transaction removed the
first draft's duplicated cleanup and redundant observed-mount branch (20→18).
The lookup reuses Store paging/bounded decoding, existing pinned-root overlap
checks and the existing retained policy publisher; it introduces no dependency
or payload-access mechanism. The five reported modified-file clone fragments
were individually checked against the saved baseline: all were already present
in `store::list`/`scan::page` or existing service tests. Total clones/cycles do not
grow in this checkpoint. The new paths/tests account for 577 NLOC, 21 functions
and 69 total CCN; the three necessary error checks remain disclosed rather than
being hidden behind metric-only wrappers.

| Local architecture dimension | Before | After |
| --- | --- | --- |
| Average / maximum CCN | 3.49 / 274 | 3.49 / 274 |
| Duplication | 6.98% | 6.98% |
| Clone groups | 4,300 | 4,300 |
| Dependency cycles | 144 | 144 |

Reports: `.fitness/portable-drives-managed-view-local.json` and
`.fitness/portable-drives-managed-view-branch.json`. Against the original
`pre-portable-drive-services` baseline, the unresolved result remains REGRESSION:
average CCN 3.44→3.49, maximum 274 unchanged, duplication 7.30%→6.98%, clone groups
4,289→4,300 and cycles 143→144. These broader remaining regressions and the
unfinished audit rows still require work.

## Retained reconciliation-root preparation checkpoint

Enrolled sync and RAM-writeback root preparation now runs on the existing four
reconciliation workers, with preparation and copying sharing a four-slot total.
The coordinator captures only registry/settings data and retained cache references.
The worker applies the existing media identity/read-only, RAM ownership,
ordinary-directory, local identity, managed-storage and cached-root checks; fresh
inventory and an unchanged mount signature bind its result. Before dispatch the
coordinator compares the exact enrollment/RAM owner and managed-path snapshot,
checks the observation epoch and current watch coverage, and repeats scheduling
admission. Stale inputs requeue without copying. The write worker checks the
captured managed boundaries again before enumeration or installation, covering a
path replaced after preparation. Existing common-baseline and copy mechanisms are
unchanged.

Preparing jobs reserve their drive and retain their intent, pins and worker slot
through actual exit. Pause cancels automatic preparation; shutdown cancels/drains
both preparation and writes before releasing the singleton. Accepted operations
in scheduling admission or the deferred queue take priority over automatic
preparation. The first draft's two catalog/image timeout failures exposed an
automatic-preparation starvation loop; checking that priority before preparation
and after its return removes it. Paused automatic intents are dropped before
performing filesystem work. Pending scheduling/preparation phases use a 20 ms
coordinator receive wait instead of adding a 200 ms idle wait per phase; idle and
long-running-copy behavior retain the prior wait. The initial native lifecycle
run's NTFS retirement check caught this added latency: its real cleanup had
already finished before independent controls completed
(`/tmp/portable-drive-sync-prepare-vm-lifecycle/report.json`). The unchanged live
retirement test passes on the host after the shorter admission wait
(`/tmp/portable-drive-sync-prepare-prune-responsive.log`). Its workload and
live-cleanup/cancellation assertions were not weakened.

Commit `d0a7143b` extends the existing executor with optional role names and makes
retained drive state comparable without changing serialization. Existing unnamed
executors keep their behavior. Storage pools use role names, and controlled
inventory fixtures now distinguish status/policy/scheduling/preparation work.
The overflow fixture deliberately holds an explicit enrollment stage on a
separate ordinary source, so the coordinator really stops draining inotify;
background sync inventory is no longer mistaken for a coordinator barrier. The
watcher-unavailable query assertion counts the moved sync-worker queries too.

The backend passes **224 tests**, with 93 opt-in tests ignored
(`/tmp/portable-drive-sync-prepare-backend-responsive.log`). New ordinary cases prove
independent sync/configuration during held preparation, retained cancellation and
singleton ownership through shutdown/restart, rejection of a plan after managed
settings change, and recovery after restoring those settings. A direct write-worker
test replaces an admitted backup path with a source alias and proves refusal
before inventory rows or destination files are created. The focused suite passes
all three selected cases, including a real stopped owned FUSE source with kernel
wait-channel evidence for the named sync worker
(`/tmp/portable-drive-sync-prepare-focused-responsive.log`). Four real FUSE-stall
scenarios, all three scheduling-admission cases and retained RAM preflight also
pass (`/tmp/portable-drive-sync-prepare-stalls.log`,
`/tmp/portable-drive-sync-prepare-admission.log`,
`/tmp/portable-drive-sync-prepare-ram-preflight.log`). Core passes **467 tests**
and **15 doctests**; its generated executor API documentation was checked
(`/tmp/portable-drive-sync-prepare-core.log`,
`/tmp/portable-drive-sync-prepare-core-docs.log`,
`/tmp/portable-drive-sync-prepare-rustdoc.log`). Four-package all-target Clippy
passes with warnings denied and the current runtime build succeeds
(`/tmp/portable-drive-sync-prepare-clippy-responsive.log`,
`/tmp/portable-drive-sync-prepare-runtime-responsive.log`).

The final native rerun passes **135 cases** across FAT32, exFAT and default NTFS3:
45 filesystem/sync cases, six live event-loss/watcher recovery cases, 57
catalog/limit/lifecycle/policy cases and 27 partition/backup/provider lifecycle
cases. Reports are
`/tmp/portable-drive-sync-prepare-responsive-vm-sync/report.json`,
`/tmp/portable-drive-sync-prepare-responsive-vm-event-loss/report.json`,
`/tmp/portable-drive-sync-prepare-responsive-vm-catalogs/report.json` and
`/tmp/portable-drive-sync-prepare-responsive-vm-lifecycle/report.json`.
The last report includes the unchanged live-retirement test that failed before
the shorter admission wait. These runs use LTS 6.18 and leave the separate
CachyOS 7.3.4 exFAT durability issue open. Final light-theme RAM acceptance passes
online writeback, removal, retained pending changes, offline export and reconnect
(`/tmp/portable-drive-sync-prepare-ui-responsive-light/report.json`); offline and
reconnected status screenshots were inspected. Formatting and diff checks pass.

Compared with `pre-sync-root-preparation`, clone groups remain 4,300, cycles 144,
average CCN 3.49 and maximum 274; duplication decreases from 6.99% to 6.98%.
The checkpoint adds 644 NLOC, 30 functions and 80 total CCN, including regression
fixtures. Shared fixture/shutdown invariants and simpler task retirement remove
the draft's eight extra clone groups. The old storage-validation hotspot is
resolved. No new hotspot or cycle remains; `run_with_cancel` increases from CCN
17 to 19 for the necessary write-time managed-path check. The comparison still
reports REGRESSION for aggregate complexity and unchanged service fragments/cycle
member ordering; the four flagged service fragments were verified present in
the starting revision. The original whole-branch gate remains open.

This advances 1.5 without closing it. Pair enrollment, RAM resumption/export
preparation, bulk/partition preparation, review/configuration-directory validation,
watch registration, mount controls and startup/recovery retain synchronous stages.
The managed-storage snapshot preserves existing catalog-header coverage; full
registered image/catalog-view admission beyond that bounded historical-header
lookup remains with 1.6. No responsiveness or managed-root requirement is marked
complete from these scoped checks.

## Retained scheduling-admission checkpoint

Queue scheduling no longer opens removable source roots or plans RAM export
destinations on the coordinator. Four retained `BackgroundJobs`/`Task` slots own
these read-only probes and device-node selector resolution. Registry-only drive
lookup stays local. Probes neither create output directories nor authorize a
write: dispatch repeats current busy/overlap checks, and the existing fresh
execution preparation remains mandatory. Each result binds an unchanged mount
inventory; a changed owner observation epoch or mount table before dispatch
causes fresh admission. In-probe mount changes fail without starting a mutation.
Unavailable source hints retain the prior behavior of leaving definitive
validation to execution preparation.

Cancellation retains accepted IDs and occupied probe slots through actual task
exit. Shutdown cancels and drains probes before storage cleanup, retaining the
singleton. Probe saturation does not block local configuration or an already
enrolled independent pair. RAM setup is checked both before probing and when a
result returns, so a concurrent result cannot replace the single preparation
owner; the early check also avoids repeating probes while that slot is busy.
The existing reconciliation preparation/queue step now lives with its module,
and routing uses one request match rather than repeated branch predicates.

The ordinary suite passes **221 tests**, with 92 opt-in cases ignored
(`/tmp/portable-drive-scope-backend-verified.log`). All three new admission
scenarios pass (`/tmp/portable-drive-scope-all-v3.log`). Four deliberately held
device-inventory probes leave a setting change and another pair responsive;
cancelling all four does not admit a fifth request until one actually exits.
The missing-session export then fails without creating its parent. The remaining
three probes retain singleton ownership through shutdown and persist all four
cancelled results without a catalog. A real stopped owned FUSE source supplies
kernel wait-channel evidence for the scheduling worker while settings and another
pair continue, then verifies cancellation/shutdown and unchanged source bytes.
Two simultaneous Copy-to-RAM probes cannot replace the first setup owner. This
case cancels before image allocation, leaves no setup journal/session, and passes
three additional repetitions
(`/tmp/portable-drive-scope-ram-serialization-repeat.log`). Four-package all-target
Clippy passes with warnings denied and the runtime build succeeds
(`/tmp/portable-drive-scope-clippy-verified.log`,
`/tmp/portable-drive-scope-runtime-verified.log`).

The native catalog matrix passes **57 cases**, 19 each on FAT32, exFAT and default
NTFS3 (`/tmp/portable-drive-scope-vm-catalogs/report.json`). It exercises live
worker-limit changes, independent/overlapping captures, queued backup exclusivity,
concurrent shutdown, explicit catalog limits, all ten capture lifecycle cases and
three bind/case/unmount policy cases. Private dark-theme RAM acceptance passes
online writeback, removal, retained pending changes, offline export and reconnect
(`/tmp/portable-drive-scope-ui-ram-dark/report.json`); pending and reconnected
status screenshots were inspected. These checks use the current runtime build.
The separate partition/backup/provider lifecycle run passes **27 cases**, nine
per format (`/tmp/portable-drive-scope-vm-lifecycle/report.json`), including
retirement/recovery responsiveness, revision-checked providers, nested catalog
refusal, external-write preflush and authorized image backup/busy refusal.
Both native runs use LTS 6.18 and leave the separate CachyOS 7.3.4 exFAT durability
issue open. Targeted formatting and diff checks pass.

Against `pre-drive-scope-admission`, clone groups remain 4,300, cycles 144,
duplication 6.99%, average CCN 3.49 and maximum 274. The implementation and
regression fixtures add 459 NLOC, 15 functions and 61 total CCN. The initially
measured probe hotspot and duplicated timing assertion were removed; no new
hotspot, clone or cycle remains. The existing operation hotspot drops from CCN 28
to 6, while the coordinator run loop stays at 26. The tool still reports
REGRESSION for total CCN growth and unchanged service-test fragments/member-order
changes; each flagged service clone was verified present in HEAD. The original
whole-branch architecture review remains open rather than being reset.

This advances 1.5 without closing it. Fresh reconciliation/RAM/bulk/partition
preparation, review validation, configuration-directory validation, mount controls
and startup/recovery still have synchronous stages needing independent work and
responsiveness evidence. This checkpoint does not claim that every operation's
admission is now asynchronous.

## Retained status-refresh checkpoint

Periodic discovery and operation-completion refreshes now use one retained
`BackgroundJobs`/`Task` worker. Same-input refreshes coalesce; changed inputs retain
one latest desired configuration. The owner keeps servicing controls and other
pairs while inventory or RAM-availability metadata is blocked. A changed RAM
directory/minimum shows a pending observation, and an older configuration's
availability result cannot replace it. Status is observational: fresh operation
admission remains independent, and a completed mount/unmount may precede its
status refresh.

Policy observation independently obtains fresh drive facts, bound to an unchanged
mount-inventory signature. It cannot reuse a stale status source to reopen
indexing. Failed inventory or a changed mount context keeps the root exclusion
and previous offline observations; an explicit retry establishes fresh evidence.
Shutdown retains active probes through actual exit and obtains a final
post-cleanup observation. Finishing a held rule during the later publication
drain cannot start an unowned late status probe. Singleton ownership and the
accepted rule's durable completion remain intact through that sequence.

Save-RAM queue scheduling now plans a missing destination's region from its
existing ordinary ancestor without creating directories. This scheduling scope
does not invent destination object identity or authorize writes. Execution keeps
the existing guarded creation and enrollment checks. Missing siblings retain
conservative name-equivalence overlap; existing aliases and file ancestors are
tested. An unknown RAM session cannot create its requested output parent.

The final ordinary backend suite passes **220 tests**, with 90 opt-in cases
ignored (`/tmp/portable-drive-refresh-backend-shutdown-final.log`). Core passes
**467 tests**, with four ignored
(`/tmp/portable-drive-refresh-ordinary-final.log`). Two real stopped-FUSE tests
pass (`/tmp/portable-drive-refresh-stalls-final.log`): kernel wait-channel evidence
proves the policy and RAM-availability workers actually block while configuration
and another pair remain responsive. The RAM test also holds the next observation
to prove the stale failure was rejected before a good result can hide it. Twelve
held-refresh configuration changes coalesce into two observations; a moved source
still receives its fresh no-index policy while displayed inventory remains old.
Four-package all-target Clippy passes with warnings denied
(`/tmp/portable-drive-refresh-clippy-shutdown-final.log`), and the runtime build
passes (`/tmp/portable-drive-refresh-runtime-final.log`).

Nine native bind/case/unmount policy cases pass across FAT32, exFAT and default
NTFS3 (`/tmp/portable-drive-refresh-vm-aliases/report.json`). The first combined
invocation incorrectly appended them after image restoration had moved the
source mount; its alias failures are retained at
`/tmp/portable-drive-refresh-vm-final/report.json` and do not count as native
coverage. The separate alias run uses its original verified mount fixture.
The clean standalone lifecycle run passes all **27 cases**, nine per format,
covering retirement/recovery responsiveness, original/backup provider validation,
nested catalog refusal, external-write preflush and authorized partition-image
backup (`/tmp/portable-drive-refresh-vm-lifecycle/report.json`). Both successful
guest runs use LTS 6.18; they do not close the separately tracked CachyOS 7.3.4
exFAT durability issue.
Private UI acceptance passes explicit metadata measurement in dark appearance
(`/tmp/portable-drive-refresh-ui-storage-dark/report.json`) and RAM pending
changes, removal, offline export and reconnection in light appearance
(`/tmp/portable-drive-refresh-ui-ram-light/report.json`). The rendered report,
offline pending status and reconnected confirmation were inspected.

Compared with `pre-drive-admission-responsiveness`, clone groups remain 4,300,
cycles 144, duplication 6.99%, average CCN 3.49 and maximum 274. The implementation
and regression fixtures add 660 NLOC and 28 functions. No refresh or modified
policy-test function exceeds CCN 15. The comparison still reports REGRESSION:
total CCN grows by 91, the flagged root/service clone fragments already exist in
HEAD, and the reported Python cycles only change member ordering. The original
`pre-portable-drive-services` comparison also remains REGRESSION (11 additional
clone groups and one cycle across the whole branch); it is not reset or waived.

This advances 1.5 without completing it. Initial discovery/recovery, fresh
source/destination admission, configuration backup-directory validation,
image/catalog controls and broader cleanup scheduling remain synchronous stages
requiring their own responsiveness evidence. Physical-device interruption,
provider lifetime and remaining no-index consumer matrices remain open.

## Historical catalog name-resolution checkpoint

The native control reproduced silent successful cleanup with retained descendants
for `Future/future` on FAT32 and exFAT. Default NTFS3 correctly kept those names
distinct. Evidence: `/tmp/portable-drive-redaction-alias-before/report.json` and
`guest.log`. A separate pinned-descriptor probe confirmed the native filesystem
returns its canonical directory spelling without enumerating children
(`/tmp/portable-drive-redaction-fd-name-probe/report.json`).

New captures optionally record the canonical source path and core's existing
`MountLifetime` in their local SQLite metadata. Exact saved paths and lexical
legacy normalization retain offline cleanup. A missing exact path instead needs
that observed original: the resolver forbids symlink traversal, validates boot,
namespace, object and non-reused mount identity, and checks the rule again before
committing. A canonical saved directory takes the indexed direct path. Otherwise
the existing bounded scan cursor checks recorded paths at the rule's depth
against current metadata, without reading file payloads or guessing collation.
The same SQLite transaction covers every resolved boundary and its durable
marker, so uncertainty rolls back earlier edits. Reader leases and compaction
remain with the existing redaction owner. No source-side metadata is introduced.

Unavailable/stale originals, unresolved saved names and older catalogs without
this context retain their cleanup intent and report an error instead of silently
completing. A newer mount cannot borrow an earlier lifetime. An explicitly chosen
whole-drive catalog exclusion still works offline and lets older uncertain
intents finish once no entries remain. This is a recovery option, not an automatic
widening of a folder exclusion. Arbitrary offline alias resolution remains open;
this checkpoint does not close 6.2–6.4 or legacy/remount/relocation coverage.

The ordinary backend suite passes **214 tests**, with 89 opt-in tests ignored
(`/tmp/portable-drive-redaction-alias-backend-final.log`). Seven new ordinary
tests cover a raw-name file with unreadable payload permissions, late aliases,
unavailable-source recovery, explicit offline root cleanup, rollback after an
unresolvable sibling, missing/forged mount context, symlink replacement, rule
retargeting and cancellation. Replay checks compare the entire retained catalog
header, including its original date and metadata generation. Backend all-target
Clippy passes with warnings denied
(`/tmp/portable-drive-redaction-alias-clippy-final.log`).

The final native report passes **six selected tests**, two each on FAT32, exFAT
and default NTFS3 (`/tmp/portable-drive-redaction-alias-final/report.json`). Four
ASCII/Unicode/nested name pairs follow the kernel's actual equivalence in each
format. Every pair refuses an intervening source bind replacement. Equivalent
directory cases remove an unrelated source sibling after capture, proving the
canonical path does not need to probe it. The case-only rename path runs on
FAT32/exFAT; default NTFS3 explicitly reports that those names are distinct.
A separate NTFS3 `nocase` run passes both tests, all four equivalent pairs and
the rename path (`/tmp/portable-drive-redaction-alias-ntfs-nocase/report.json`).
FAT32/exFAT in that separate run are setup-only, not extra test cases. The real
FUSE legacy-reader retention test also passes
(`/tmp/portable-drive-redaction-alias-fuse.log`). These guest runs use LTS 6.18
and do not resolve the separately tracked CachyOS 7.3.4 exFAT durability issue.

Architecture retains 4,300 clone groups and 144 cycles, average CCN 3.49, maximum
274 and 6.99% duplication. Splitting source admission, canonical-directory matching
and the bounded fallback removes the initially measured CCN 23 resolver hotspot.
The replay assertion reuses one full-header invariant. No new clone group, cycle
or redaction hotspot remains; whole-branch REGRESSION is still open.

The UI follow-up shows an unmount suggestion only while a catalog actually has
a mounted view. Unmounted cleanup failures retain their reason. The settings
completion notice now directs people to catalog status instead of implying
unmounting alone guarantees cleanup. Fifteen Files drive/policy presentation
tests pass (`/tmp/portable-drive-redaction-alias-files-tests.log`); the final
backend rerun passes the same 214 tests
(`/tmp/portable-drive-redaction-alias-backend-notice-final.log`). Four-package
all-target Clippy passes with warnings denied
(`/tmp/portable-drive-redaction-alias-clippy-notice-final.log`), and the final
runtime build succeeds (`/tmp/portable-drive-redaction-alias-runtime-notice-final.log`).

The extended private redaction scenario passes in dark and light appearances:
`/tmp/portable-drive-redaction-alias-ui-extended-dark/report.json` and
`/tmp/portable-drive-redaction-alias-ui-final-light/report.json`. It retains a real
FUSE reader through a refused unmount, reopens the redacted view, physically moves
the owned source offline, observes the unresolved alias and unchanged entry/date
counts, and shows its actual error without an unmount instruction. An explicit
whole-drive exclusion then clears all pending intents and displays zero entries;
the source's original bytes survive restoration. The light run includes the final
completion-notice wording; the dark run precedes that wording-only adjustment.
Pending and cleared screenshots were inspected in both appearances, with the
cleared light view explicitly checked for the absence of the pending message.
Targeted Rust formatting, Python syntax and diff checks pass. No new clone group,
cycle or UI-harness hotspot is introduced by this follow-up.

## Retained policy-observation checkpoint

Policy publication no longer resolves removable-media metadata on the coordinator.
One retained `BackgroundJobs`/`Task` observer owns mount routing and temporary
source pins; only the coordinator installs its current result through the existing
guarded atomic policy writer. A changed input first publishes a root exclusion,
retaining the last descriptor-free offline-owner observations. One latest desired
input replaces intermediate requests. Stale results cannot reopen indexing or
complete a newer rule, and an explicit rule retry requires a fresh observation
even if its saved flags are unchanged. Observation failure keeps indexing paused.

Rule edits operate on local state without generic source pin admission. At most
16 applied rules await policy publication; further operations use the existing
bounded deferred queue. Cancellation before application prevents the edit, while
cancellation after application retains its actual result. A successful rule is
not reported complete until its policy has been installed. Shutdown retains the
observer, accepted rule records and singleton until the task actually exits.

The ordinary backend suite passes **207 tests**, with 87 opt-in cases ignored
(`/tmp/portable-drive-policy-worker-backend-final.log`). Core passes **467 tests**,
with four opt-in cases ignored
(`/tmp/portable-drive-policy-worker-ordinary-final.log`). Controlled end-to-end
tests hold the observer while configuration and independent sync complete, apply
16 rules while skipping intermediate observation backlogs, cancel a queued rule
without saving it, retain an applied rule after cancellation, and verify shutdown,
singleton exclusion, restart and replay. A failed same-input retry control caught
sharing of an older observation; the fresh-observation requirement fixes it.

The opt-in native test suspends only its owned, unreaped FUSE helper and confirms
the policy worker's actual kernel wait (`wchan=fuse_chan_send`). While the helper
is stopped, configuration completes within two seconds and a separate pair
copies an edit. The rule remains unfinished behind the root exclusion; resuming
the child completes publication and the rule. A scoped guard resumes the child
on unwinding. Evidence: `/tmp/portable-drive-policy-worker-native-final.log`.

Four-package all-target Clippy passes with warnings denied
(`/tmp/portable-drive-policy-worker-clippy-final.log`), and the file-manager,
CLI, catalog/mount helpers and fixture build successfully
(`/tmp/portable-drive-policy-worker-runtime-build.log`). The rebuilt application
passes private light policy-editor acceptance, including unchanged saves beyond
status pagination, and dark Jobs/storage acceptance with sync bookkeeping
separate from optional catalogs. Reports and inspected screenshots are in
`/tmp/portable-drive-policy-worker-policy-light/` and
`/tmp/portable-drive-policy-worker-storage-dark/`. The LTS guest also passes all
nine native bind/future-case/origin-removal policy cases across FAT32, exFAT and
NTFS3 (`/tmp/portable-drive-policy-worker-vm-aliases/report.json`).
The retained-maintenance/catalog-provider/authorized-image bundle also passes
**27 cases**, nine per FAT32, exFAT and NTFS3 GPT partition, including live
independent sync during retirement, startup recovery, FUSE revision checks,
flush/remount durability and UDisks image publication/restoration. Evidence:
`/tmp/portable-drive-policy-worker-vm-lifecycle/report.json` and `guest.log`.
This LTS acceptance does not resolve the separate CachyOS 7.3.4 exFAT issue or
the cross-driver precision limitation. Targeted formatting and diff checks pass.

Architecture remains at 4,300 clone groups, 144 cycles, average CCN 3.49, maximum
274 and 7.00% duplication. The policy lifecycle has its own module and reuses the
existing task, guarded writer and operation executor. The generic operation
dispatcher decreases from CCN 29 to 28. The run loop increases from 25 to 26 for
the required retained shutdown drain. No new clone group, cycle or policy-module
hotspot is introduced; the whole-branch REGRESSION remains open.

This closes the demonstrated policy-observation stall, not the full coordinator
responsiveness requirement. Discovery, startup recovery, source/destination
admission, image/catalog mount controls and remaining local-state work still
need their separate matrices. Historical offline case aliases and broader
consumer/relocation coverage remain open. Items 1.5, 1.6 and 6.2–6.4 remain Partial.

## Legacy offline redaction spelling checkpoint

A control reproduced silent cleanup failure for an older accepted intent using
`private//./nested/`: the operation completed but left the canonical saved
descendant row. Evidence: `/tmp/portable-drive-legacy-redaction-before.log`.
The attempted `.` control failed input validation during setup; it is not
evidence of silent root-redaction failure and does not change root-address rules.

Redaction now derives SQL boundaries and ancestor updates through the same
`Path::components` lexical normalization used for current rule addresses. The
accepted intent ID and durable replay marker remain unchanged. The regression
test uses a raw non-UTF-8 name, makes the original source path unavailable before
cleanup, verifies the excluded boundary and removed descendants, checks preserved
source bytes, and replays the original intent without a second metadata revision.
No source lookup, collation guess or new normalization helper is introduced.

The full ordinary backend suite passes **205 tests** with 86 opt-in tests ignored
(`/tmp/portable-drive-legacy-redaction-verified.log`); backend all-target Clippy
passes with warnings denied (`/tmp/portable-drive-legacy-redaction-clippy.log`).
Architecture retains 4,300 clone groups and 144 cycles, average CCN 3.49, maximum
274 and 7.00% duplication, with no new hotspot from this fix. Whole-branch
REGRESSION remains open. Targeted formatting and `git diff --check` pass.

Filesystem case aliases in historical offline snapshots are still a separate
gap: lexical normalization does not supply an old volume's name-equivalence
table. Items 6.2–6.4 remain Partial.

## Catalog capture name-equivalence checkpoint

A separate native control reproduced the same lexical bypass in catalog metadata
capture (`/tmp/portable-drive-vm-catalog-case-before/report.json`): FAT32/exFAT
descended into a future folder excluded using another spelling. Default NTFS3
correctly treated the tested spellings as distinct. This test uses `catalog=false`
with `index=true`; it does not depend on search-index exclusion.

The streaming scanner now compares the current rule object's device/inode with
the observed boundary entry through `Root::metadata`, at the rule's component
depth and before hashing or directory descent. Existing literal prefix matching
remains first. The existing NO_XDEV/no-symlink source-root checks still govern
every rule lookup, and cancellation is checked between lookups. No case-fold
table, directory-wide list, new content cache or persistent inode is introduced.
These lookups run only for configured catalog exclusions; sync and full backup
inventories retain empty exclusion lists. This matcher is separate from the
shared background-index policy because the two flags are independent and the
scanner retains a guarded source root with stricter no-symlink traversal.

The reviewed disposable run passes **seven native tests**: two each on FAT32,
exFAT and default NTFS3, plus the new four-pair capture test on NTFS3 `nocase`.
Each equivalent folder contains 32 hidden files with a 16-entry capture cap.
Equivalent boundaries are marked excluded, no descendants or hashes are saved,
ordinary metadata is present and at most three entries are consumed. Distinct
names remain eligible and reach the explicit cap. The companion existing test
also verifies full backup and enrolled sync inclusion on each source format.
Report: `/tmp/portable-drive-vm-catalog-case-reviewed/report.json`; the earlier
green six-test run before fixture consolidation is
`/tmp/portable-drive-vm-catalog-case-final/report.json`.

The ordinary backend suite passes **204 tests**, with 86 opt-in tests ignored
(`/tmp/portable-drive-catalog-case-backend-final.log`). Architecture review found
a duplicated native capture setup; the native fixture now owns its shared
guarded-source/state/capture sequence. The final comparison returns to 4,300
clone groups and 144 cycles, average CCN 3.49, maximum 274 and 7.00% duplication.
No new hotspot is reported here; the whole-branch regression remains open.

Capture-side matching does not prove historical offline redaction matching.
That matching is still lexical, and wider replacement races, alias/driver
matrices and policy-observation responsiveness remain open. Items 6.2–6.4 remain
Partial. Backend all-target Clippy passes with warnings denied
(`/tmp/portable-drive-catalog-case-clippy.log`); targeted Rust formatting and
`git diff --check` pass.

## Future-name equivalence checkpoint

After `ee3f397e`, a new disposable-guest control reproduced a search-index policy
bypass: save an exclusion for nonexistent `private/Future`, create
`private/future/secret`, and inspect admission without another publication.
FAT32 and exFAT resolved the two spellings to the same directory but allowed the
file; default NTFS3 treated them as distinct and correctly allowed it. Evidence:
`/tmp/portable-drive-vm-future-case-before/report.json` and `guest.log`.

The shared matcher now resolves the current rule through its known origin view,
validates that mount lifetime, and compares it with the candidate's corresponding
ancestor using pinned kernel identities. It persists no extra inode and reads no
payload or directory listing. Delete/recreation follows the current path, rather
than retaining an obsolete inode. A host test proves same-level hard-link
equivalence, release after deletion and matching the replacement object. Existing
literal prefixes remain the inexpensive first check. Metadata uncertainty and
ancestry outside the accessible candidate view continue to fail closed.

First-time rules with only partial views cannot prove disjointness from lexical
case alone. Those uncertain views are now excluded in full; routing retains the
precise projection when an original whole-volume view is available. The native
origin-removal test covers exact and alternate rule spellings without an older
policy. This conservative outcome is exposed in the user documentation.

Final native acceptance passes **nine tests**, three each on FAT32, exFAT and
default NTFS3 (`/tmp/portable-drive-vm-future-case-final/report.json`). The new
test contains four name pairs: `Future/future`, `Résumé/résumé`,
`Ångström/ångström` and `Future/Inner` versus `future/inner`. Each checks both
kernel-reported equivalence and ordinary-file allowance. Under these actual
mount settings FAT32 does not fold the Å pair, whereas exFAT does; default NTFS3
folds none. A separate NTFS3 `nocase` run passes all four equivalences
(`/tmp/portable-drive-vm-future-case-ntfs-nocase/report.json`). The other two
filesystems are setup-only in that separate run, not additional test cases.

Ordinary suites pass **204 backend tests** (85 opt-in ignored) and **467 core
tests** (four opt-in ignored), in
`/tmp/portable-drive-case-alias-ordinary-final.log`. Four-package all-target
Clippy passes with warnings denied (`/tmp/portable-drive-case-alias-clippy.log`).
Files policy consumers pass 19 tests
(`/tmp/portable-drive-case-alias-files-tests.log`); the owned Btrfs subvolume
fixture also passes the updated ordinary-file allowance checks
(`/tmp/portable-drive-case-alias-btrfs.log`). Targeted formatting and
`git diff --check` pass.
Architecture retains 4,300 clone groups, 144 cycles, average CCN 3.49 and maximum
274; duplication is 7.00%. Separating current-rule lookup/lifetime validation
from candidate-ancestor comparison removes the initially reported CCN 17 hotspot
without duplicating the kernel pin/identity mechanisms. No new hotspot is
reported for this checkpoint; whole-branch REGRESSION remains open.

This evidence does not close 1.6, 6.2 or 6.3. Saved catalog metadata matching and
redaction, wider relocation/consumer coverage, observation responsiveness and the
remaining driver/mount-option matrices still need their own evidence.

## Observed no-index alias checkpoint

Commit `c0ea5aad` moves the existing four-field mount lifetime into core, preserving
its serialized representation for image views and sync fingerprint provenance.
Core also owns mount-table parsing/projection and event-driven observations.
The fixed mountinfo/boot interfaces are pinned and verified as procfs files before
opening them for bounded metadata reads; a replaced leaf cannot invoke an
ordinary device open callback. No generic decoder or payload reader is added.

The policy file now carries source filesystem coordinates, named exclusion owners
and boot/namespace/non-reused mount observations. Client matching uses temporary
O_PATH metadata pins, kernel mount IDs and observed mount roots. It does not retain
media descriptors or rescan mountinfo for each file. An event invalidates the old
observation; new publication refreshes even a renamed mountpoint parent. Metadata
failure, missing provenance and stale snapshots fail closed. Equivalent verified
publications retain the immutable Arc shared with existing cache retirement.

Offline owners retain their known filesystem exclusion while an alias remains
mounted in the same boot/namespace. Old literal paths are not applied to unrelated
replacement media. Removing a rule releases its retained observations, and
returning the original path refreshes its lifetime. FAT/exFAT/NTFS rules are routed
through the current partition views, including a first-time rule on a subtree-only
view. Generic drive routing refuses that subtree as a whole-partition root.
Routing and publication must share a mount signature. Mounted catalog/image paths
are fetched from their indexed mount registries in bounded key pages; a test skips
2,200 invalid historical headers and preserves all 261 mounted paths, including
raw names. The local policy file is included in explicit storage accounting.

The origin-removal regression failed on FAT32 and NTFS before retention was added
(`/tmp/portable-drive-vm-alias-origin-control/report.json`). Its exFAT sequence
stopped at an external FUSE mount-helper restore failure and is not evidence for
that product assertion. Restoration now explicitly uses the native kernel path.
Bare loop volumes remain outside removable inventory; their real mount routing
is tested through the same selector used by production discovery. Earlier attempts
to rename a mounted directory itself failed setup with EBUSY; the final test moves
its ordinary parent instead.

Final disposable LTS acceptance passes **six cases**: two per native FAT32, exFAT
and NTFS3 source. Cases cover whole-directory/subtree/file binds, symlink aliases,
new-mount invalidation, stale and republished renamed-parent views, ordinary-file
allowance, origin unmount/republication, first-time partial-view policy and
subtree-root refusal. Source unmount succeeds with clients retaining their
observations, proving no media descriptor is held. Evidence:
`/tmp/portable-drive-vm-routed-alias-final/report.json` and `guest.log`.

A real Btrfs subvolume control failed before correcting per-object device-number
assumptions (`/tmp/portable-drive-alias-btrfs-before.log`). Kernel Btrfs getattr uses
per-subvolume device numbers, so same-mount continuity now uses the non-reused
mount ID while projection uses the backing mount record. Exact object validation
is unchanged. The owned writable fixture passes private/public admission and
subvolume-boundary checks (`/tmp/portable-drive-alias-btrfs-verified.log`) with VFS
cleanup. The host's unprivileged delete ioctl refusal is not an elevation request;
ordinary removal works and leaves no fixture. See the primary
[Btrfs getattr source](https://raw.githubusercontent.com/torvalds/linux/master/fs/btrfs/inode.c)
and [mount poll source](https://raw.githubusercontent.com/torvalds/linux/master/fs/proc_namespace.c)
for the kernel behavior used by these observations.

Ordinary checks pass **204 backend tests** (84 opt-in ignored) and **466 core tests**
(four opt-in ignored), recorded in `/tmp/portable-drive-alias-routed-verified.log`.
Files policy tests pass 19 cases (`/tmp/portable-drive-alias-files-policy-tests.log`).
The policy doctest and rendered core API documentation pass; generated pages for
IndexPolicy, MountLifetime and Watcher were inspected. Final four-package
all-target Clippy passes with warnings denied
(`/tmp/portable-drive-alias-final-clippy.log`). Private dark storage acceptance
and light policy-editor acceptance pass; the final report/editor screenshots
were inspected (`/tmp/portable-drive-alias-storage_dark/report.json` and
`/tmp/portable-drive-alias-policy_light/report.json`). The former includes the
policy snapshot in apparent registry storage, and the latter preserves the
independent saved flags beyond status pagination.
The final core doctest suite passes all 14 cases and current core API generation
passes (`/tmp/portable-drive-alias-final-doc-tests.log` and
`/tmp/portable-drive-alias-final-rustdoc.log`). Targeted Rust formatting and
`git diff --check` pass.

The final architecture comparison retains 4,300 clone groups and 144 cycles,
average CCN 3.49, maximum 274 and 7.01% duplication. No new hotspot in this alias
implementation is reported. Whole-branch classification remains REGRESSION
against the original baseline (+11 clone groups and +1 cycle); that wider review
remains open. Mount observation/projection and lifetime validation are reused
from core rather than duplicated in policy clients. Policy owners and view
routing are necessary to retain exclusions when their original mount disappears;
they do not introduce another filesystem payload reader or content cache.

Items 1.6, 6.2 and 6.3 remain Partial. Case-fold matching, wider relocation and
consumer coverage, unknown/unsupported-driver behavior and the full interruption
and responsiveness matrices are not proved by these six cases. In particular,
policy metadata observation still participates in the owner's publication path;
unavailable/hung metadata needs its responsiveness gate. The known 7.3.4 exFAT
durability limitation remains separately open; these alias cases use the LTS guest.

## Persistent policy address checkpoint

Rule writes now resolve a discovered device selector to an unambiguous persistent
drive ID before acceptance. Execution uses that binding; it does not resolve the
device node again. A controlled queue test reuses the node for another partition
before delivery and proves the saved policy remains with the original ID. The
same request identity returns the original accepted/completed operation after
reuse. Duplicate persistent identities are refused even when one device node
would otherwise select a single clone. Stable identities remain editable offline.

Relative paths now share canonical lexical keys across repeated separators,
trailing separators and interior dot components. Raw Unix bytes survive. A
versioned, bounded-page local migration merges legacy aliases with logical AND
for each admission flag, preserving all exclusions. An injected failure after
more than one page rolls back every replacement and the migration marker;
retry and a second no-op migration preserve all 1,100 rules. Explicit replacement
can subsequently enable both flags without leaving a hidden old exclusion.
Mismatched saved keys are refused before writes, and invalid parent/NUL addresses
create neither rules nor accepted operations.

Preparation runs outside the cancellation/admission mutex and SQLite write
transaction. Admission then repeats its existing replay and closing checks before
recording the prepared request. A held-inventory test proves an independent
Configure request completes and another connection can take a write transaction
before selector preparation is released. This necessary two-stage admission
raises its measured CCN from 16 to 18; it avoids introducing a second state owner,
lock wrapper or pool. Per-record migration and its transaction boundary are
separate, with neither flagged for excessive complexity. Clone groups remain
4,300 and dependency cycles 144, unchanged from the accounting checkpoint;
whole-branch architecture classification remains REGRESSION, with average CCN
3.49, maximum 274 and duplication 7.01%.

The ordinary backend suite passes **203 tests**, with **82 opt-in tests ignored**
(`/tmp/portable-drive-rule-address-backend-verified.log`). Eleven ordinary policy
coverage tests include the eight new address cases; backend all-target Clippy
passes with warnings denied (`/tmp/portable-drive-rule-address-clippy.log`). The
queued RAM-save cancellation fixture now waits for the owner's actual periodic
inventory gate instead of relying on a Rule request to trigger discovery: Rule
selector preparation intentionally happens before admission. Its original
no-destination-creation and retained cancellation assertions remain and pass.

Private dark/light acceptance seeds policies via actual `clipctl drives policy`
commands with a device selector and `many//`, verifies their stored canonical
persistent address, ages them beyond status pagination, then opens both editors
and saves unchanged flags. Reports:
`/tmp/portable-drive-rule-address-dark/report.json` and
`/tmp/portable-drive-rule-address-light/report.json`. No live desktop service,
privileged host mount or real device payload was used.

Item 6.2 remains Partial: lexical spelling normalization is not filesystem
case-fold, directory-bind or policy relocation coverage. Legacy development
records containing only `/dev/...` have no evidence to safely attach them to a
current partition; they are retained without automatic rebinding, and the full
review/migration experience remains unfinished with the wider alias work.

## Explicit local metadata accounting checkpoint

Jobs → Measure local metadata and `clipctl drives storage` now submit a retained
background operation. Routine status polling and opening Jobs do not measure or
prompt for a backup directory. The report separates baseline names/fingerprints,
sync/RAM inventories, pending paths and registry rows from registered optional
catalog files. Logical row bytes exclude page/index overhead; database/WAL/shared
memory lengths are separate apparent-size observations and must not be added to
their logical components. Missing catalog files are counted explicitly. Search
service databases and backup payloads remain outside this owner's report.

The implementation reuses the retained bulk pool and keeps control requests and
independent synchronization responsive. One read-only SQLite snapshot uses
byte-length aggregates instead of decoding all stored JSON. Keyset pages bound
catalog identifiers; catalog files are only statted, including invalid SQLite
payloads in the test. O_PATH identity pins avoid disturbing SQLite's process-wide
POSIX locks. Replaced state roots and database/working-file aliases are refused.
Cancellation interrupts the SQL VM; the actual 30-second deadline also interrupts
a streamed billion-row query without publishing a partial successful report.

A no-index/no-catalog enrolled pair still copies its complete payload and retains
its required baseline. Measurement succeeds after removing the source from the
inventory and renaming its directory; the dated completed report survives daemon
shutdown. The ordinary backend suite passes **195 tests**, with **82 opt-in tests
ignored** (`/tmp/portable-drive-storage-backend-verified.log`). The explicit real
budget run passes six selected cases including the 30-second timeout
(`/tmp/portable-drive-storage-budget-tests.log`); the later additional alias guard
passes with the six ordinary accounting checks
(`/tmp/portable-drive-storage-guard-tests.log`). Core/CLI/Files drive tests pass
**26 cases**, and all-target Clippy for all four affected packages passes with
warnings denied (`/tmp/portable-drive-storage-host-tests-final.log` and
`/tmp/portable-drive-storage-clippy.log`).

Dark/light private-desktop acceptance exercises explicit Jobs measurement with
both policy flags disabled, verifies the full four-path sync baseline and zero
optional catalogs, then submits and completes a separate actual CLI measurement.
Reports: `/tmp/portable-drive-storage-dark-v5/report.json` and
`/tmp/portable-drive-storage-light-final/report.json`. Screenshots retain the dated
report and separate categories. Setup completion notices are dismissed before
locating Jobs because their status dock moves the sidebar; earlier locator-only
failures are not evidence of product acceptance.

The original-baseline architecture comparison remains REGRESSION: 4,300 clone
groups, 144 cycles, average CCN 3.49, maximum 274, duplication 7.02%. This checkpoint
adds no further clone group or dependency cycle and no flagged production
function in the measurement, worker or dialog paths. Existing branch-wide
architecture findings still need final review. Item 6.2 remains Partial for rule
address aliases and selector handling.

## Mounted-original revision checkpoint

Metadata-only mounted originals now require their captured root and full
observable per-file revision, rather than only size and modification time.
Validation uses the same retained descriptor as FileSource and repeats its
revision check after the fuller comparison. The regression test failed before
the change and passes afterward for changed bytes/ctime, replaced inode,
different captured root, legacy missing details and unknown change time.
Known digests retain their existing content-validation path.

Mounted originals can also reuse a verified matching file-backup manifest's
fingerprint at open time. This uses the existing bounded candidate list,
manifest verification and catalog-mount admission guard; it does not add another
registry scan, retain all candidate roots or alter capture's metadata-only
policy. Real source/FUSE tests pass on FAT32, exFAT and NTFS3: unchanged originals
read normally; a same-size/restored-mtime rewrite falls back to a valid backup;
replacing the original inode invalidates an already-open source handle; absent
backup plus changed identity returns ESTALE; explicit refresh reads new bytes.
The FAT32 fixture actually retains its entire metadata revision after the
rewrite, exercising fingerprint validation instead of assuming ctime changed.

The three provider cases (original revisions, file-backup tampering and nested
catalog-mount refusal) pass on all three formats in
`/tmp/portable-drive-vm-external-write-control/guest.log`. That whole guest report
is **not** green: its separate exFAT durability control fails, as described in
the following checkpoint. Host provider/FUSE acceptance passes all 31 selected
cases (`/tmp/portable-drive-original-provider-fuse-verified.log`), and the
source-payload-read trace control passes
(`/tmp/portable-drive-original-provider-source-trace.log`). Ordinary backend
tests pass 189 cases, with 81 opt-in cases ignored
(`/tmp/portable-drive-provider-and-flush-backend.log`).
All-target backend Clippy passes with warnings denied
(`/tmp/portable-drive-provider-and-flush-clippy-final.log`). The original-baseline
architecture comparison still reports REGRESSION across the branch, with 4,300
clone groups, 144 cycles, average CCN 3.49, maximum 274 and duplication 7.02%.
There is no additional clone group or cycle from this checkpoint.

Item 6.7 remains Partial. Unobservable same-inode changes without a trusted
fingerprint, source remount/revision ambiguity and cross-driver precision still
need work; this checkpoint does not claim exact byte identity from metadata.

## Whole-filesystem pre-unmount flush and isolated exFAT kernel regression

Partition preparation now retains its admitted ordinary source root through the
existing Flush worker and calls guarded Root::flush after enrolled pairs finish.
This covers ordinary application writes even with no enrollment. Failure or
cancellation prevents unmount admission, and the worker releases its root before
the authority stage. No new executor or unmount path was added. The ordinary
189-test backend suite and all-target Clippy with warnings denied pass as
recorded above. An owned unprivileged FUSE fixture also passes external-reader
busy refusal, successful pin retirement, independent RAM writeback during a held
unmount and retained completed cancellation
(`/tmp/portable-drive-pre-unmount-flush-live.log`).

The durability failure has now been reduced outside little-clip. The standalone
`scripts/drive_tools/bind_durability.sh` uses no application executable, FUSE
helper or system bus. A plain directory bind/unmount/removal followed by a new
write, timestamp update, syncfs, native unmount and native read-only remount
reproduces zeros on `7.3.4-1-cachyos` exFAT. Explicit file fsync does not prevent
it. File binds and ordinary create/remove controls pass. All three filesystem
formats pass the identical directory-bind probe with `6.18.60-2-cachyos-lts`.
Fresh-volume application durability controls also pass on 7.3.4. This establishes
a guest-kernel/filesystem regression with a directory-bind trigger, rather than
an image-copy or missing file-fsync explanation. No host kernel was changed.

Evidence: `/tmp/portable-drive-vm-fresh-durability/report.json`,
`/tmp/portable-drive-vm-fsync-durability/report.json`,
`/tmp/portable-drive-vm-durability-prefix-nested/report.json`,
`/tmp/portable-drive-vm-bind-durability-directory/report.json`,
`/tmp/portable-drive-vm-standalone-bind-final-current/report.json`,
`/tmp/portable-drive-vm-standalone-bind-final-current-fsync/report.json`, and
`/tmp/portable-drive-vm-standalone-bind-final-lts/report.json`. The standalone
script's shell syntax and early host refusal pass. The initial standalone run
with an unsupported touch date syntax failed setup and supplies no durability
evidence; the final probe uses the verified POSIX timestamp form.

**Current-kernel negative evidence remains open.** After source-file creation/deletion and
catalog/provider operations, the guest's exFAT source can lose a newly written
file's bytes across syncfs and unmount. The cached file reads the expected
payload immediately before preparation; a kernel remount reads the same length
of zeros afterward. Both the partition-image checksum and a fresh authorized
raw-partition checksum agree, and a native kernel mount of that image also reads
zeros. Therefore a matching raw-image checksum alone does not close this
durability case. Adding the filesystem-wide preflush did not resolve it.

The separate ignored test
`service::tests::native_images::native_external_write_flush_survives_unmount_without_imaging`
reproduces the exFAT failure without the backup copy or a running coordinator:
ordinary write, modification-time restoration, Root::flush, UDisks unmount, then
a read-only kernel remount. FAT32 and NTFS3 pass both the kernel and UDisks
remount controls. The test follows the same three provider tests that expose the
allocation/revision history; this context must be retained when reproducing.
Evidence: `/tmp/portable-drive-vm-external-write-control/report.json` and its
`guest.log`. The strengthened image test has a separate kernel image-mount
control; evidence is `/tmp/portable-drive-vm-pre-unmount-flush/report.json`.
Both reports correctly say failure. Do not replace these with the earlier green
fresh-volume image results or count the exFAT format as passing this sequence.

The standalone probe and cross-kernel comparison now isolate the kernel-specific
trigger. Keep the affected 7.3.4 evidence as an explicit compatibility limitation
and use the separate LTS matrix to assess application behavior. Items 4.3, 5.1,
5.6, 7.3 and the wider interruption/durability gates remain Partial. No host
block device, privileged mount or live desktop service was used.

The complete nine-case bundle per filesystem now passes on the LTS kernel:
four maintenance cases, original revisions, file-backup tampering, nested catalog
mount refusal, direct flush/remount durability and the authorized image lifecycle
(27 selected cases; `/tmp/portable-drive-vm-lts-drive-acceptance-final/report.json`).
The initial LTS bundle failed a timing assumption in the startup-maintenance
fixture: enrollment consumed the remaining cleanup interval. The fixture now
enrolls the independent pair before restart, preserving its strict live-work
checks during Configure, sync, shutdown and restart. All four maintenance cases
also pass on the host in 25.61 seconds
(`/tmp/portable-drive-maintenance-preenrolled-host.log`). This test correction
does not change the maintenance implementation or weaken its assertions.
The original-baseline architecture comparison remains REGRESSION with 4,300
clone groups, 144 cycles, average CCN 3.49, maximum 274 and duplication 7.02%;
this follow-up adds no clone group or cycle.

## Retained maintenance checkpoint

Follow-up native acceptance passes all nine selected maintenance/provider/image
cases per FAT32, exFAT and NTFS3 partition (27 cases total). The two 10,000-file
responsiveness cases exercise explicit cancel/retry and automatic shutdown/restart
on each source format. The guest report is
`/tmp/portable-drive-vm-maintenance/report.json`, with test results in its
`guest.log`. exFAT's userspace image provider still loses fractional modification
time and correctly returns ESTALE; this does not close the precision gate.

Legacy destination retirement now atomically retains its root policy enrollment
before dropping the final cleanup journal. New publication also uses this same
registry writer. A fault-injection test removes all prior root enrollments,
uses an invalid-UTF-8/control-character path, withdraws the old location's last
version with its source offline, and fails the root-registry insert after data
and manifest removal. The journal retains the exclusion until retry succeeds.
Two subsequent daemon starts, with no backup preference, retain the exclusion
and reject sync enrollment into the old location. The ordinary backend suite
passes 188 tests (79 opt-in cases ignored), and all-target Clippy passes with
warnings denied. Evidence: `/tmp/portable-drive-legacy-root-tests.log`,
`/tmp/portable-drive-legacy-root-backend.log`, and
`/tmp/portable-drive-legacy-root-clippy.log`.
The updated four-case maintenance bundle, native versioned-file backup and
authorized image lifecycle also pass on each FAT32/exFAT/NTFS3 partition
(18 selected cases; `/tmp/portable-drive-vm-legacy-roots/report.json`). The
architecture comparison retains 4,300 clone groups, 144 cycles, average CCN
3.48 and maximum 274. A repeated policy assertion was consolidated in the test
fixture; retirement finalization's CCN 16 includes the necessary checked parent
derivation and atomic root enrollment. No new clone group or cycle remains
from this follow-up.

Explicit pruning and startup backup recovery now share the existing retained
bulk pool with catalog maintenance. The owner schedules bounded rowid passes;
workers perform manifest checks, publication and tree retirement. Recovery
identifiers and pending publication decoding are bounded. Cancellation reaches
manifest hashing and retirement. User cancellation persists a paused retirement;
shutdown cancellation leaves automatic recovery resumable. Prepared and retiring
legacy destinations remain excluded during their journal lifetime. A recovered
older publication cannot roll the current registry or filesystem reference back
over a newer completed version, including with misleading wall-clock dates.

Host acceptance uses 10,000-file withdrawn versions with the source offline.
Both explicit pruning and startup recovery keep Configure and an independent
pair's sync responsive while retirement remains active. The explicit case cancels
and retries; the startup case shuts down and restarts before completion. All three
maintenance tests pass (28.50 seconds, 18,596 KiB peak child RSS). The ordinary
backend suite passes 187 tests, with 79 opt-in cases ignored; all-target backend
Clippy passes with warnings denied. Unprivileged real Btrfs retention also passes
after these changes. Evidence: `/tmp/portable-drive-maintenance-live.log`,
`/tmp/portable-drive-maintenance-backend-final.log`,
`/tmp/portable-drive-maintenance-clippy-final.log`, and
`/tmp/portable-drive-maintenance-btrfs.log`.

The original architecture-baseline comparison still reports REGRESSION across
the full branch: 4,300 clone groups and 144 cycles, unchanged from the preceding
retention checkpoint. Average CCN is 3.48, maximum 274 and duplication 7.03%.
Publication installation drops from CCN 51 to 39 by separating artifact
installation from current-reference/registry publication. The remaining
branch-wide findings still require final review.

Items 1.5 and 4.6 remain Partial: source/destination pin admission, remaining
mount controls, slower storage, native-format responsiveness and wider fault
matrices need further evidence. Legacy roots remain protected after final journal
removal; bind/case-fold/relocation aliases remain in the wider no-index work.

## Durable backup retirement checkpoint

Pruning now withdraws a selected completed version and inserts its versioned local
backup-prune intent atomically before any filesystem mutation. Selection preserves
the existing per-kind keep count, current pointers and descending registration
order when wall-clock dates tie. Parent write/search/read-only admission happens
before withdrawal. Current/publishing/mounted versions and changed completed
records are refused again inside the transaction. Raw current-pointer protection
works even when a completed record is missing.

Cleanup retains exclusive artifact ownership through the initial attempt. A
no-overwrite rename moves the artifact to .pruning-{UUID} in its identity-checked
parent. The version-1 JSON intent retains the Backup, parent StorageIdentity,
quarantine observation and paused state. File/directory identities are required
on every recovery lookup, and unknown versions/layouts are refused. Manifest
checksum/header validation precedes payload deletion; metadata retirement uses
the existing guarded checksummed deletion. Final parent fsync precedes atomic
journal/recovery-record removal. Withdrawn versions cannot appear as complete
backup providers or incremental bases.

The existing publication recovery entrypoint also visits retiring versions in
bounded key pages, with 128-byte identifier and 64-KiB JSON decode limits. Failed
attempts retain DriveRecovery details. Cancellation persists paused=true and
startup leaves it paused; another explicit prune request resumes it. Successful
per-version removals remain counted if a later candidate fails. Retirement uses a
bounded stack of the existing guarded scan frames rather than leaving a second
full tree index in operational state. Traversal refuses foreign mounts before
opening them and never follows a symlink payload. Owner directory permissions can
be repaired only inside the withdrawn tree.

Btrfs retirement first uses the ordinary subvolume deletion command. On this
host's mount it returns EPERM without user_subvol_rm_allowed; the fallback clears
the retired owned root's read-only property, then performs descriptor-relative
VFS removal. The same retained-handle property setter seals new backups, replacing
duplicated command construction. The current version stays sealed and untouched.
No daemon elevation, mount-option change, privileged host mount or source-drive
metadata file is introduced. Btrfs subvolume roots may have another st_dev without
a mount crossing: admission retains the existing NO_XDEV child pin and requires
the exact saved StorageIdentity instead of weakening ordinary recursive traversal.

Six ordinary tests cover atomic withdrawal faults, parent permission refusal,
raw current-pointer protection, cancellation/restart/explicit retry, six replaced
or corrupt input cases, and six abrupt-exit subprocess boundaries. The child exits
with the WAL connection and relevant pins/leases live, without Rust cleanup.
Boundaries include withdrawal, a lost-quarantine-ack control, quarantine, partial
deletion, absent artifact and absent manifest. A reopened store recovers twice
without advertising partial data or damaging current bytes. The simulated
filesystem boundaries do not replace the still-open live-device interruption and
full daemon responsiveness matrix.

Final ordinary backend results: 183 pass, 77 explicit fixtures ignored. The fresh
helper passes all 30 host provider cases, including the missing-status open-reader
guard. Backend all-target clippy with warnings denied, targeted formatting and
whitespace checks pass. The six-child source-read trace still passes. Logs use
`/tmp/portable-drive-retention-journal-` with backend/fuse/trace/clippy final logs.

The real unprivileged Btrfs acceptance prunes two sealed older snapshots while
preserving current bytes and an outside symlink target. It exercises raw-named
nested files and directory permissions. Its write control returns EROFS before pruning.
The syscall trace proves both deletion ioctls return EPERM, both retired roots are
unsealed, and guarded rmdir removes only those roots. Evidence:
`/tmp/portable-drive-retention-journal-btrfs-final.log` and its `.trace` companion.
The owned Btrfs fixture is removed without elevation. A first test incorrectly
equated statvfs mount flags with subvolume read-only state; the actual write control
replaces that assumption. Stable equal-date selection was also corrected after a
test caught reversed registration order in the new visitor-based plan.

`/tmp/portable-drive-vm-retention-journal/report.json` records successful FAT32,
exFAT and NTFS profiles, no timeout, QEMU exit 0 and one LITTLE_CLIP_VM_RESULT=0.
Each profile runs six selected native cases. The authorized partition-image case
now explicitly configures retention, prunes its older image through the service,
verifies its manifest is gone and hashes the retained current image exactly.
The other cases retain file-backup/catalog inclusion, provider, recursion and
unsupported fingerprint-promotion checks. Known exFAT timestamp loss remains
explicitly stale.

Architecture: 4300 clone groups and 144 cycles, unchanged from the preceding
reader checkpoint; duplication 7.03%, average CCN 3.49 and maximum 274. Initial
clone reports were removed by sharing the subvolume property mechanism, bounded
entity reader and overlapping crash fixtures. Cohesive admission, withdrawal,
artifact cleanup and finalization phases eliminate the new CCN>15 reports.
Structural analysis still flags artifact open, withdrawal and finalization as
central resource/transaction boundaries; those required joins remain for the
final branch review. Necessary journal/recovery work adds complexity, but no new
clone or cycle is accepted by this checkpoint. The original-baseline branch result
remains REGRESSION. Filtered report:
`.fitness/portable-drives-retirement-journal-architecture.json`.

Items 4.6/6.8 remain Partial for the wider provider/prune/device interruption and
retention responsiveness gates. The complete goal remains active.

## Backup retention reader checkpoint

Two negative tests reproduced deletion of a backup supplying an open catalog
descriptor and missed mounted-reader status beyond 1,000 records. Both are fixed.
Evidence: `/tmp/portable-drive-retention-readers-negative.log`.

File-backup providers acquire nonblocking shared locks on an independently opened,
guarded root-directory descriptor and retain that descriptor until OpenFile drops.
Pruning needs the matching exclusive lock before touching the tree. Both direct
readers and the separate FUSE helper remain protected independently of status
publication. Contention returns a busy result rather than waiting on the server
or coordinator. Identity, revision and content validation remain required after
admission; the lease does not substitute for them.

Mounted-catalog admission now visits a transactionally fixed set of all catalog
records through the existing bounded entity visitor. It checks both published
mounts and actual catalog mount sources, protecting older helpers without the
new per-provider lease. It does not use a status-page cut-off. The new separate
FUSE test removes the catalog status record while retaining its open file, then
proves that pruning is refused, the original bytes remain readable, and pruning
succeeds after release and helper exit.

Final backend tests pass 177 cases (75 explicit fixtures ignored); the fresh
helper passes all 30 selected host provider cases. Backend all-target clippy with
warnings denied, targeted formatting and whitespace checks pass. Logs:
`/tmp/portable-drive-retention-readers-{backend,fuse}-final.log` and
`/tmp/portable-drive-retention-readers-clippy.log`.

Architecture metrics retain 4300 clone groups, 144 cycles, 7.04% duplication,
average CCN 3.48 and maximum 274. A shared captured-file fixture removes the
initially reported test clone. New admission/lease functions have no CCN hotspot;
the graph analysis flags the unchanged provider backup_entry function for final
branch review. The original-baseline result remains REGRESSION. Filtered report:
`.fitness/portable-drives-retention-readers-architecture.json`.

Items 4.6/6.8 remain Partial. Durable retirement, Btrfs deletion capability and
interrupted cleanup still need implementation and acceptance. This reader guard
does not claim those gates or retention responsiveness are complete.

## Metadata-only catalog file-provider checkpoint

Two new negative tests reproduced wrong-byte acceptance: a completed file backup
could be altered while preserving size/mtime, and a newer backup could substitute
a changed source file with matching size/mtime. Both catalog entries lacked a
captured digest. Evidence: `/tmp/portable-drive-provider-manifests-negative.log`.

File providers now retain the completed Backup record through admission. Without
a catalog digest, they require its checksummed completed manifest, validate the
manifest header and captured source-root device/inode against the catalog, and
match the full recorded source file revision and raw path. They then hash the
retained provider descriptor against the manifest's SHA-256 before returning any
contents. Existing captured digests can still authorize exact bytes without
optional manifest enrichment, while changed timestamps remain stale. Missing
legacy source identities or manifests require refresh or an existing captured
digest. A stale newest version can fall back to a verified older match; open
handles retain their original provider and detect subsequent changes.

The completed manifest locator is shared with history enrichment. Point inventory
lookups now limit JSON records to 64 KiB before decoding, and optional sync hash
imports reuse that reader instead of owning another SQL/decoder path. Normal
inventory rows contain bounded metadata rather than payloads; malformed oversized
records return an error rather than allocating arbitrary JSON strings. No schema
or removable-media metadata files are added.

Manifest reads also use a held ordinary parent and the existing descriptor-relative
NO_XDEV input path. A manifest bind-mounted to the serving catalog must be refused
before a foreign FUSE open, preventing recursion in its single-threaded server.
The same guard applies to publication verification and optional hash enrichment.
Checksum/header admission and caller queries remain bound to one retained file,
with final file and parent validation. An explicit negative VM using the preceding
helper hung in the expanded recursive-provider test and hit its 90-second guest
deadline: `/tmp/portable-drive-vm-provider-manifests-negative-shared/report.json`.
An earlier harness attempt named an unshared host /tmp helper and failed to launch;
that attempt is not recursion evidence.

Five ordinary revision tests cover tampering, source changes, raw names, fifteen
manifest/source-record faults, known-digest compatibility and older-version
fallback. The new real FUSE case verifies ESTALE on altered bytes, an already open
handle and a corrupt manifest while listing/stat remain available. The native
case runs both direct and actual FUSE acceptance on each source filesystem.

Final ordinary backend results: 175 pass, 74 explicit fixtures ignored. The fresh
helper passes all 27 selected host provider cases. Final all-target backend clippy
with warnings denied, targeted formatting and whitespace checks pass. The existing
six-child strace acceptance still verifies no source payload reads for current
backup, historical backup and sync enrichment, with deliberate read controls.
Logs: `/tmp/portable-drive-provider-manifests-{backend,fuse,trace,clippy}-final.log`.

`/tmp/portable-drive-vm-provider-manifests/report.json` records success without
timeout, QEMU exit 0 and exactly LITTLE_CLIP_VM_RESULT=0. Each real FAT32/exFAT/NTFS
profile passes six selected cases: new metadata-only backup/FUSE validation,
recursive payload/manifest refusal, unsupported hash-promotion refusal, versioned
file backups, exclusion versus full backup/sync inclusion, and authorized image
backup/read-only providers with the denial-child control. Recursive-provider
refusal finishes in about 0.12 seconds per profile. Existing exFAT image timestamp
precision loss remains explicitly stale.

A real Btrfs read-only file backup also supplies multi-megabyte catalog reads
through the actual helper and preserves all 22 FUSE read-only mutation refusals.
Evidence: `/tmp/portable-drive-provider-manifests-btrfs.log`. The read test passed;
the outer cleanup initially returned EPERM from the subvolume deletion ioctl on
this host mount without user_subvol_rm_allowed. Only the owned fixture's read-only
property was then cleared, and ordinary directory removal deleted the complete
owned tree without elevation. No fixture or mount remains. This reinforces the
still-open Btrfs retention/capability gate rather than claiming cleanup acceptance.

Architecture comparison retains 4300 clone groups, 144 cycles, duplication 7.04%,
average CCN 3.48 and maximum 274. Sharing native fixture setup removed the initial
new clone. Separating checksum/header admission from retained-path/callback
lifetime removes the guarded reader's initial CCN=17 hotspot; neither phase nor
the new provider functions has a final reported hotspot. Remaining scope flags
predate this checkpoint. The branch result remains REGRESSION against the original
baseline. Filtered report: `.fitness/portable-drives-provider-manifests-architecture.json`.

This checkpoint does not make coarse source metadata
proof of byte equality, fix original-provider uncertainty, round mismatched image
timestamps or close the provider lifetime/concurrency matrix. Per-open manifest
verification streams its full checksum input; capture remains metadata-only.
Items 6.7/6.8 and the branch-wide completion goal remain Partial/active.

## Historical backup fingerprint checkpoint

Capture now tries the explicit current completed file backup first, then completed
history in reverse registration order. Matching drive/evidence, kind, identifier,
manifest location, checksum/header, queried-change provenance, source-root identity
and full per-file revision remain required. It does not select prepared publications
or change current-version pointers. Each candidate has an independent transaction:
failure cannot discard earlier imports, and older candidates cannot replace a
verified current hash. Raw file names remain lossless.

A single verification allowance starts at the effective catalog byte budget. The
existing guarded manifest reader reserves the exact FileSource-observed length
before hashing, even if verification fails. Oversized inputs are refused before
reading; cancellation/zero deadlines detected before admission leave the allowance
untouched. The new core observed_size accessor returns that captured length rather
than refreshing it from a potentially changed file. Existing FileSource checks and
bounded positional hashing remain authoritative. It does not change revision-key
representation. Header/source/provenance records use the shared bounded entity
reader; backup records/rows are limited to 64 KiB before decoding.

An additive kind/rowid index supports history without a growing in-memory list,
a full-history sort or status-page cut-off. Startup upgrades existing state in
place without changing database versions. Standalone pre-index callers retain
current-version enrichment; daemon startup enables history. Verified manifests
stream their rows and query captured paths through the existing index. A missing
eligible-file count is computed once, imports decrement it only after commit,
and completed coverage stops further historical verification. Empty/no-candidate
catalogs avoid that count. Time and cancellation checks span the complete search.

Seven focused history cases cover twelve current-candidate faults, explicit old
current pointers and changed clock values, independent rollback/gap filling,
aggregate allowance refusal and larger-limit recovery, over 1,100 newer unrelated
records, old-index migration and raw file names. They retain older manifest bytes
unchanged. The trace acceptance exercises current backup, sync and historical
fallback, each with no-read and deliberate source-read controls. It also verifies
that an already-covered older manifest is not read.

Evidence: `/tmp/portable-drive-history-hashes-backend-final.log` records the final
ordinary backend run (170 pass, 72 ignored); the explicit FUSE, trace and native
fixtures below were run separately. Final backend all-target clippy passes with
warnings denied (`/tmp/portable-drive-history-hashes-clippy-final.log`).
Nine core guarded file-source tests pass, including unchanged observed length
after source growth; all twelve core doctests pass. The rendered observed_size
summary and its resolved check_file link were inspected. Logs use
`/tmp/portable-drive-history-hashes-`. The fresh helper passes 21 host FUSE provider
cases. `/tmp/portable-drive-vm-history-hashes/report.json` passes FAT32, exFAT and
NTFS: each profile checks unsupported promotion/reuse refusal, ordinary versioned
backups, catalog policy versus full backup/sync inclusion, and real authorized
imaging/read-only providers with explicit denial-child verification. The separately
tracked exFAT fractional-time limitation remains unchanged. No host mount, attached
medium or live desktop daemon was used.

Architecture comparison retains 4300 clone groups, 144 cycles, average CCN 3.48
and maximum 274; duplication is 7.04% versus the original baseline's 7.30%.
The branch-wide result is still REGRESSION. New history/resource functions have
no reported CCN hotspot; the structural tool flags catalog/hashes.rs:merge for
the final architecture review. Bounded decoding is shared with sync provenance.
The existing publication install/seal and Store.visit flags and short scan/store
clone predate this checkpoint. Filtered checkpoint report with full metric deltas:
`.fitness/portable-drives-history-hashes-architecture.json`.
Item 6.7 stays Partial for uncertain provider revisions and cross-driver precision;
no broader feature gate is marked complete by this checkpoint.

## Sync fingerprint enrichment checkpoint

Portable full-scan caches now publish versioned source provenance atomically with
their scan rows. It includes drive/evidence, lossless subtree, filesystem/inode/birth
identity, boot, complete namespace, unique mount ID and a generated row cohort.
Only queried-change-capable local sources with a known birth identity qualify.
The existing scan writer tags freshly verified portable rows; it does not run a
second tree pass to add markers. Named portable observations update their rows
under the same proven context. An incoming copy does not inherit the destination's
old fingerprint. A later fresh observation can make that file eligible.

Catalog enrichment reads one registry snapshot, visits captured entries once and
finds candidates through ancestor-prefix lookups and existing indexed scan/path
queries. It checks full revision, canonical relative row path and matching row
cohort, with at most 512 enrollment candidates, 16 KiB enrollment/provenance rows
and 64 KiB fingerprint rows. Cancellation and the original catalog time/byte
budgets remain in force. Optional failure rolls back sync enrichment while retaining
ordinary metadata and any prior verified backup enrichment. Existing catalog,
manifest and ordinary state versions stay unchanged; absent cache-row markers
serialize exactly as before. Markers and provenance live only in operational state.

Legacy/mismatched generations cannot be relabeled: poisoned-digest controls force
fresh hashing before a new provenance record can be published. Faults in full-scan
or named-row publication retain completed file effects, the old scan/provenance
and common baselines; a clean retry performs no needless copy. Missing/future or
changed provenance, raw subtree names, changed same-size/mtime revisions, oversized
rows/registries, late malformed rows, backup digest priority and named incoming
copies have targeted coverage.

Review also found two existing reuse-admission gaps. Named directory/root events
could fall back to full scans with reuse enabled despite unknown observation
coverage. Direct full-scan calls could request reuse on coarse/unknown filesystems.
Fallbacks now take fresh scans, and execution checks each root's cache capability.
Owned poisoned-cache controls prove these checks rather than relying on timing.

Shared boot/namespace/mount continuity is extracted from the image provider into
one backend owner (`ebe4e8cb`). Image observations retain their exact flat JSON
fields, verified by a legacy representation fixture and real image-provider tests.
Boot identity remains a fixed, bounded, non-consuming procfs read with filesystem
and no-follow/nonblocking checks.

Final evidence: `/tmp/portable-drive-sync-hashes-backend-verified.log` passes 163
ordinary backend cases (72 explicit fixtures ignored). The 21 host FUSE provider
cases pass in `/tmp/portable-drive-sync-hashes-providers.log`. The explicit strace
case passes for backup and sync capture, with negative/no-read and positive/read
controls for both; traces are `/tmp/portable-drive-catalog-hash-source-trace-{backup,sync}-{false,true}.log`.
All-target backend clippy with warnings denied and changed-source rustfmt/whitespace
checks pass. The final guest report
`/tmp/portable-drive-vm-sync-hash-providers-verified/report.json` passes all three
native source profiles, each with coarse-source/generation refusal, union/conflicts,
deletion policy, catalog exclusion versus full sync/backup inclusion, and real
authorized imaging/read-only provider lifetime checks. The image parent requires
its explicit unprivileged denial child marker as before. The known exFAT FUSE
fractional-time limitation is unchanged.

The earlier combined guest report is intentionally retained as unsuccessful:
imaging changed the source mount path before later fixed-path fixtures ran, whose
filesystem guard correctly refused the exposed tmpfs directory. The final command
runs fixed-path cases first and imaging last. No host mount, attached medium or
live desktop daemon was used.

Architecture still reports REGRESSION against the original baseline: 4300 clone
groups versus 4289, 144 cycles versus 143, average CCN 3.48 versus 3.44, max 274
unchanged and duplication 7.05% versus 7.30%. Clone/cycle counts are unchanged
from `3a4981b1`, with no new scope hotspot or clone after sharing metadata fallback
assertions and separating candidate selection from snapshot orchestration. Existing
scan/reconciliation functions gain the required generation/capability branches;
those guards bind the new reuse behavior, not parallel algorithms. Report:
`.fitness/portable-drives-sync-hashes-architecture.json`. Older manifest enrichment,
uncertain provider revisions, cross-driver precision and the broader feature gates
remain open; item 6.7 is still Partial.

## Configurable catalog worker checkpoint

`drives.catalog_workers` now defaults to one and accepts 1..4 concurrent captures.
The coordinator retains a bounded map of accepted tasks using the existing bulk
executor, retaining each task through delivery and shutdown. Catalogs share the
registry but claim only their independent source for scheduling; captures of the
same partition or overlapping source serialize. Backups remain exclusive with
captures, and metadata maintenance waits for all active captures. Lowering the
setting changes future admission without cancelling accepted work. Status now
publishes accepted settings before advertising Configure completion, independently
of potentially slow subsequent inventory refresh.

The owned host fixture passes default admission, live increase/decrease, four
simultaneous captures, repeated/same-root aliases, an independent queued backup,
and concurrent shutdown/restart with no source inventory. A separate held-inventory
test verifies the completion/settings ordering. The full ordinary backend suite
passes 152 tests (71 explicit fixtures ignored); nine core drive tests and fourteen
Files drive tests pass. Dark and light UI runs each pass 22 observations with a
custom count of three displayed and all per-run budgets preserved.

Final native acceptance passes on FAT32, exFAT and NTFS in
`/tmp/portable-drive-vm-catalog-workers-bounded/report.json`: each profile runs
four worker cases, two per-run limit cases and ten capture lifecycle cases. The
40,000-file fixture uses small directories and empty ordinary files, keeping the
metadata workload within the guest's exFAT allocation budget. The first flat
fixture timed out and exposed the configuration-status race; the first grouped
fixture ran out of exFAT space before capture admission. Those unsuccessful runs
remain recorded under `/tmp/portable-drive-vm-catalog-workers` and
`/tmp/portable-drive-vm-catalog-workers-verified`; neither counts as passing evidence.

The final owned host worker acceptance passes four cases in
`/tmp/portable-drive-catalog-workers-host-bounded.log`. Broader ordinary backend
results are `/tmp/portable-drive-catalog-workers-backend.log`; core/Files and
all-target clippy logs use `/tmp/portable-drive-catalog-workers-`. Dark/light
reports are `/tmp/portable-drive-catalog-workers-{dark,light}/report.json`.
Both UI runs show the custom count of three and preserve configuration through
review cancellation, reset, limited capture and explicit larger capture. No
catalog is accidentally mounted. Final test-only fixture adjustment is covered
by the passing native/host cases and backend all-target clippy. Changed-source
rustfmt, Python compilation and diff whitespace checks pass.

The original-baseline architecture result remains REGRESSION with 4300 clone
groups, 144 cycles, average CCN 3.48, maximum 274 and duplication 7.05%. None of
those counts worsen versus the preceding committed checkpoint. Resource pinning
now has its own admission phase instead of a nested closure in the scheduling
method; no touched new hotspot or clone remains. The existing executor, retained
write-task delivery, scopes and cleanup scheduler are reused with no dependency
addition. Report: `.fitness/portable-drives-catalog-workers-architecture.json`.
Other identity/provider/no-index, responsiveness and final feature gates remain open.

## Catalog capture lifecycle checkpoint

Captures now write inside a private, identity-bound staging directory only after
committing an ownership journal. Cancellation retires the owned SQLite database
and sidecars. A crash leaves a durable intent for the existing bounded maintenance
worker: unfinished captures are retired; closed, fsynced and checksummed captures
are installed without overwrite and advertised transactionally. Registry publication
also queues exclusions added after capture began and clears the ownership intent.
Published catalogs, including subsequently redacted metadata, are never replaced
by an older recovery snapshot.

Ten lifecycle cases pass on host and each native FAT32/exFAT/NTFS source. They cover
cancellation after a committed 128-entry batch, a real child exit after that batch,
a separate exit after sealing a valid cloned metadata snapshot, failed advertisement
with live-daemon recovery while the source is offline, replaced parent/stage/file
identities, unexpected staging entries, same-size changed bytes, extended database
size, late exclusions and stale intents after redaction. Unknown/replaced artifacts
are retained with recovery status. Only empty allocations can precede the initial
ownership commit; this does not claim cleanup of arbitrary legacy/unbound files.

Evidence: `/tmp/portable-drive-catalog-lifecycle-negative.log` reproduces the old
unpublished-database leak. The final backend run passes 150 tests (69 explicitly
ignored); `/tmp/portable-drive-vm-catalog-lifecycle-verified/report.json` passes all
three native profiles, each with ten lifecycle and two limit cases. Final targeted
lifecycle tests pass again after clippy cleanup. The freshly built FUSE helper passes
all 21 host provider cases. All-target backend clippy with warnings denied,
changed-source formatting and diff whitespace checks pass. Logs use the prefix
`/tmp/portable-drive-catalog-lifecycle-`.

The original-baseline architecture result remains REGRESSION: 4300 clone groups
versus 4289, 144 cycles versus 143, average CCN 3.48 versus 3.44, maximum 274
unchanged, duplication 7.05% versus 7.30%. This checkpoint introduces no additional
reported clone/hotspot compared with its preceding committed checkpoint. Shared
recovery classification, maintenance scheduling and redaction assertions avoid
parallel mechanisms. Report: `.fitness/portable-drives-catalog-lifecycle-architecture.json`.
Configurable capture workers were unfinished at that checkpoint and are covered above. Broader feature-wide acceptance remains unfinished.

## Explicit catalog limits for one capture

Save / update catalog now opens a review with entry, database-byte, depth and
time controls, larger-run and configured-limit buttons, partial-coverage disclosure
and the existing single bulk-worker policy. Review cancellation submits no work.
Starting a reviewed capture sends all four chosen values, so a later global
configuration change cannot silently change that selection. CLI flags can
override individual fields; omitted fields inherit the worker's captured custom
daemon settings. The effective budgets are stored with both registry and catalog
header metadata and displayed in catalog descriptions. Older catalogs retain
unknown budgets rather than invented defaults.

The new CatalogWithLimits request is distinct from the unchanged legacy Catalog
request. A legacy protocol fixture proves old daemons reject explicit limits;
ordinary catalog requests retain byte-identical serialized fingerprints.
Override decoding rejects unknown field names. Shared core validation refuses
unusable byte/depth/time budgets before any catalog directory or database is
created. The existing whole-service configuration validator uses that same
validation. Per-run changes never write global configuration, backup preferences
or removable media.

Eight core drive tests, ten CLI tests and fourteen Files drive tests pass. The
two new live-Service tests prove that a configured five-entry capture remains
partial, an explicit larger run completes while inheriting custom byte/depth/time
settings, limits survive catalog database reopen, and the following ordinary
capture retains its original cap. Four invalid override cases leave failed
operations, no catalog database/directory and unchanged preferences. The tests
pass on host storage and each real FAT32/exFAT/NTFS source in the disposable
guest: `/tmp/portable-drive-vm-catalog-limits/report.json`, with success=true,
no timeout, one successful guest marker and three two-test passing groups.

Private compositor acceptance in dark and light appearances verifies review,
expansion followed by Cancel, expansion followed by resetting to configured
limits and a partial capture, and a larger complete capture without changing
defaults. Reports: `/tmp/portable-drive-catalog-limits-dark-final/report.json`
and `/tmp/portable-drive-catalog-limits-light-final/report.json`. Raw rendered
review screenshots are retained alongside the reports; both pass all 22
observations. The saved databases independently confirm a two-entry partial
capture and three-entry complete capture with the selected, distinct budgets.
The harness reuses its
verified Cancel-button interior instead of matching the word "cancel" in body
text, and dismisses the configuration completion notice before locating the
sidebar row. The update token distinguishes review opening from the separately
listed saved-catalog mount action; no catalog may become mounted during this
scenario. Bounded retries open only the review, before the separately verified
Start action. Early missing-OCR-model and wrong-target harness runs are retained
separately; final runs use the existing `/tmp/little-clip-tessdata`.

All 140 ordinary backend tests pass (68 explicit fixtures ignored), as do
all-target clippy for core, CLI, Files and drives under denied warnings, targeted
Rust formatting, Python compilation and whitespace checks. Logs use
`/tmp/portable-drive-catalog-limits-` with `all-build.log`, `ui-build.log`,
`core.log`, `cli.log`, `ui-unit.log`, `host.log`, `backend.log`, `vm.log`,
`clippy.log` and the appearance-specific logs.

Architecture remains REGRESSION against the original baseline: 4300 clones,
144 cycles, average CCN 3.48, maximum 274 and duplication 7.06%. No new clone
group or dependency cycle is reported. Capture adds one necessary validation
guard before database creation (CCN 15 to 16); the existing branch-wide
architecture cleanup remains open. Report:
`.fitness/portable-drives-catalog-limits-architecture.json`.
This completes the explicit larger-run flow, not all of 6.5: configurable worker
limits and unpublished-capture cancellation/restart cleanup still need work.

## Periodic recovery from unavailable watches

Watch registration failures now retain incomplete-coverage state after the
one-shot full-comparison request has been consumed. The configured periodic
boundary requests another incremental rebuild, so restored kernel watch quota
can repair previously missed descendants. Ordinary intervening polls do not
restart the traversal. Unknown/incomplete coverage disables full-scan fingerprint
reuse. Fresh comparisons of specifically notified paths remain available within
validated retained roots, independently from reuse eligibility.

An unavailable inotify instance previously made every 200 ms coordinator tick
request another complete comparison. The coordinator now takes the configured
periodic fallback and retries instance creation at that boundary. Recovery's full
flag invalidates older cached roots and their epoch. Explicit synchronization
still runs without inotify. RAM session/backing/lifetime validation is shared
through the existing RAM session owner, and the symmetric prior/current root
checks use one common comparison for both sides. No formats, public protocols,
configuration defaults or removable-device contents are added by this change.

The guest watch-quota fixture limits the kernel to one watch. Its root registers,
the nested descendants fail, coverage remains incomplete and intervening polls
neither claim complete coverage nor retry. After quota is restored, the periodic
boundary rebuilds all three watches and later nested writes produce events.
The live Service fixture sets the instance limit to zero before startup, proves
that explicit initial synchronization still copies data, and bounds owner
inventory calls while idle to reject continuous complete comparisons. Restoring
capacity and advancing the configured periodic boundary creates an actual
inotify descriptor, verified through this process's descriptor metadata. A fresh
comparison and restored one-hour interval are followed by event-driven copying;
shutdown releases the descriptor. Only the guarded disposable guest changes
kernel limits.

Accepted report: `/tmp/portable-drive-vm-watch-retry-accepted/report.json`. It
runs six watcher tests, both live event-loss/retry tests and both RAM population
recovery tests on each real FAT32/exFAT/NTFS source. The report must have
success=true, no timeout, one successful guest marker and all nine expected
passing test groups. All 138 ordinary backend tests pass (68 explicit fixtures
ignored), with drive all-target clippy under denied warnings, targeted Rust
formatting and whitespace checks. Logs use `/tmp/portable-drive-watch-retry-`
with `accepted-build.log`, `accepted.log`, `backend-accepted.log`, `clippy.log`
and `fmt.log`.

The original-baseline architecture result remains REGRESSION: 4300 clone groups,
144 cycles, average CCN 3.48, maximum 274 and duplication 7.07%. Cohesive RAM
admission validation and symmetric cache checks reduce the observed
prepare_sync_pair CCN from 27 during this step to 15, without omitting a guard.
There are no additional reported touched hotspots, clone groups or cycles.
Report: `.fitness/portable-drives-watch-retry-architecture.json`.
Configured traversal-budget/permission failures, active-worker event loss and
mount-inventory loss remain separately unfinished.

## Rebuilding directory watches after kernel queue overflow

A lost directory-creation event previously left its subtree permanently unwatched,
even after the full comparison repaired its data. A disposable-guest negative
test reproduces missing later nested-file notifications on FAT32, exFAT and NTFS:
`/tmp/portable-drive-vm-watch-overflow-negative/report.json` is expected failure
evidence. A cfg(test) observation flag proves the actual event parser consumed
IN_Q_OVERFLOW, including its unknown watch descriptor; the test also verifies
that the directory-creation events themselves were dropped.

The watcher now replaces its inotify instance after overflow and queues every
retained root for incremental re-registration and traversal. Old watches retire
before their kernel watch quota is reused. Existing five-millisecond/4096-step
registration work and watch/path/depth budgets remain in force. Roots still
waiting to register survive another rebuild, and scope retirement releases their
pins. Rebuilding does no filesystem traversal synchronously. If new-instance
creation fails, the old owner remains live, coverage stays incomplete and a
later tick retries. The daemon's existing full-coverage loss path clears cached
root observations and advances its epoch, preventing an older worker completion
from re-establishing them.

The [inotify manual](https://man7.org/linux/man-pages/man7/inotify.7.html)
documents the per-instance queue limit, dropped events, overflow notification and
the need to rebuild after lost coverage. Only the owned guest changes that limit;
no host sysctl, attached media, desktop or live user daemon is touched.

The accepted direct report is
`/tmp/portable-drive-vm-watch-overflow-accepted/report.json`: success=true, no
timeout, one successful guest marker and five passing watcher tests on each
native source filesystem. Two real overflow cycles per format create missed
subtrees beneath the root and an existing child. Once registration settles,
later writes in both produce ordinary path notifications without a full scan.
An ordinary host test additionally interrupts rebuilding before registration,
rebuilds again, retires one queued scope and verifies the other still observes
writes and releases its pins.

A separate live-Service fixture holds the existing inventory callback while
generating overflow, preserving file size/mtime during edits on both sides,
deleting one portable file under the default restore policy and creating
one-sided data plus an unseen nested directory. Inventory facts stay identical
and the comparison interval is one hour. Both trees recover their union, the
deleted file returns, and exactly one complete unresolved conflict preserves
the portable/local variants while retaining both original edits. After another
quiet owner-inventory interval, a new nested edit promptly reaches its peer.
There is no GUI or explicit reconciliation request after enrollment. Accepted
report: `/tmp/portable-drive-vm-watch-overflow-service-quiet/report.json`, with
three passing one-test groups and successful, non-timeout completion. An earlier
non-quiet fixture run is retained separately; the quiet run is authoritative.

All 138 ordinary backend tests pass (66 explicit fixtures ignored), together
with drive all-target clippy under denied warnings, targeted Rust formatting and
whitespace checks. Logs use `/tmp/portable-drive-watch-overflow-` with
`backend-final.log`, `final-build.log`, `host.log`, `service-quiet.log` and
`clippy-final.log`. The original-baseline architecture result remains REGRESSION:
4300 clone groups, 144 cycles, average CCN 3.48, maximum 274 and duplication
7.07%, with no additional reported hotspot, clone group or dependency cycle.
Report: `.fitness/portable-drives-watch-overflow-architecture.json`.
Registration-limit/retry, event loss during an active mutation and mount-inventory
loss remain unfinished; this checkpoint does not complete those broader rows.

## Common-baseline recovery after interrupted synchronization

Plan item 2.1 is now Complete. Existing service fixtures cover guarded subtree
enrollment and later link/relocation refusal. The shared reconciliation fixture
now accepts the engine's existing progress callback. New tests persist a selected
subtree pair, retain its local directory identity and reopen its actual registry
after interruption; there are no new production hooks or schema changes.

Twenty cases exercise both copy directions, initial installations and replacement
of an earlier common version. After the first file and its baseline commit, each
case injects cancellation, source disappearance, source bytes changed with size
and modification time preserved, destination changes, or a SQLite baseline
publication failure on the next file. Assertions distinguish the exact failure,
retained completed bytes, uncommitted later paths and each per-file baseline.
The database fault occurs after the next file has actually been installed, so
that completed write remains visible despite the stale comparison baseline.

After reopening the registry, a fresh comparison converges verified data and
retains the identity/revision of previously installed files instead of copying
them again. Concurrent destination edits preserve both conflict variants on both
sides and retain the original baseline. Two additional cases fail the baseline
DELETE after the physical deletion, then reopen and reconcile: neither direction
resurrects the deleted file, and the obsolete baseline is removed. These are
per-file baseline proofs; copying-stage operation-ledger accounting, event loss
and the broader deletion/conflict matrices remain in their separate partial rows.

Both tests pass on owned host storage and on each real FAT32, exFAT and NTFS
source in the disposable VM (22 scenarios per filesystem). Accepted report:
`/tmp/portable-drive-vm-sync-baseline-accepted/report.json`, with success=true,
no timeout, exactly one successful guest marker and three two-test passing
groups. The complete ordinary backend suite passes: 137 tests, 64 explicit
fixtures ignored. Drive all-target clippy with warnings denied, targeted Rust
formatting and whitespace checks pass. Logs use
`/tmp/portable-drive-sync-baseline-` with `host.log`, `backend.log`,
`tests-build.log`, `vm.log` and `clippy.log`.

The original-baseline architecture result remains REGRESSION: 4300 clone groups,
144 cycles, average CCN 3.48, maximum 274 and duplication 7.07%. There is no
additional reported hotspot, clone group or dependency cycle from these tests.
Report: `.fitness/portable-drives-sync-baseline-architecture.json`.

## Initial RAM population interleavings and recovery

Plan item 3.3 is now Complete. Inspection confirms preparation publishes an
incomplete session, initial/resume requests set the initialization flag, roots
are watched before worker submission, and the retained worker performs initial
and catch-up comparisons before its result is published. The successful-result
transaction is the only path enabling the new session's ready state. Directory
inventory stays in bounded SQLite batches and file data uses fixed-size streaming
buffers, independently from the coordinator and GUI.

New tests use the actual worker's per-file progress callback, the shared existing
bounded RAM fixture and real FUSE mounts. After `a` has been installed and before
`b`, a source edit preserves both size and modification time and a new `c` is
added outside the original inventory. A one-pass control deliberately misses both
changes; initialization's catch-up converges all bytes before ready publication.
The persisted session remains non-browsable until that successful result is
published. This is live collection, not an atomic filesystem snapshot; ongoing
later edits retain their normal pending/watch semantics under 3.4.

Three deterministic failure cases cancel, remove `b`, or change its bytes while
preserving size/mtime after the initial inventory. They assert the specific
cancellation/ENOENT/digest-mismatch result, complete `a` retention, no installed
staging or `b`, initialized/live backing, paused incomplete state, retained full
check and no drive confirmation. An explicit fresh comparison then preserves
all source bytes, enables browsing, unpauses the pair and acknowledges only the
successful work. The fixture reuses TestDrives within cfg(test); no production
hooks, helper protocol, runtime behavior or persisted schema changed.

The two parent tests pass both on owned host storage and against each real
FAT32/exFAT/NTFS source in the disposable guest. The final guest report is
`/tmp/portable-drive-vm-ram-population-accepted/report.json`, with success=true,
no timeout, one successful guest marker and three two-test passing groups.
Host log: `/tmp/portable-drive-ram-population-host-accepted.log`.
The live coordinator's existing cancellation/resume test passes in
`/tmp/portable-drive-ram-population-owner-cancel.log`, retaining accepted `a`,
refusing eject while incomplete and completing/resuming the larger file before
enabling browsing. The separate 1 GB population fixture keeps another actual RAM
session promptly writable: `/tmp/portable-drive-ram-population-owner-responsive.log`.

All 135 ordinary backend tests pass (64 explicit fixtures ignored), as do the
drive all-target clippy gate with warnings denied, targeted Rust formatting and
whitespace checks. Logs use `/tmp/portable-drive-ram-population-` with
`backend.log`, `tests-accepted-build.log`, `clippy.log` and `fmt.log`.
No host mount privileges, attached media, live daemon or desktop were used.

The original-baseline architecture result remains REGRESSION: 4300 clone groups,
144 cycles, average CCN 3.48, maximum 274 and duplication 7.07%. Shared barrier,
convergence and publication assertions remove the two initial fixture clones.
There is no additional reported hotspot, clone group or dependency cycle.
Report: `.fitness/portable-drives-ram-population-architecture.json`.
Memory-pressure, event-loss and removal/device-transport matrices remain under
their existing separate rows; this does not complete the whole accepted plan.

## RAM directory fallback and private backing

Plan item 3.2 is now Complete. The isolated guest overlays `/tmp` with actual
FAT32, exFAT and NTFS mounts rather than assuming the host's tmpfs layout.
Twelve child-environment cases per source format prove default XDG/shm fallback,
unset/missing/disk-backed XDG, a symlink resolving to verified tmpfs, explicit
disk-backed/tmpfs/read-only overrides, no usable candidate, read-only default
locations and writable-tmpfs `/tmp` preference. The parent environment is unchanged.

The negative run reproduced selection of a read-only XDG directory on all three
profiles: `/tmp/portable-drive-vm-ram-fallback-negative/report.json` is expected
failure evidence. Selection now skips unusable default candidates, and an explicit
non-default override fails instead of being redirected. The existing backup
destination write/search/read-only check is shared through Root's retained
directory admission, preserving execution-time mutation checks and backup space
accounting. No configuration defaults, public formats or removable contents changed.

Each successful case verifies the chosen root and backing image are actually on
tmpfs, the directory is 0700 and image 0600, then mounts the bounded filesystem,
writes/flushes/reads bytes, stops the helper and discards the owned backing. These
prove location and private backing, not the separate memory/admission pressure
requirements in 3.1/3.7. Tmpfs can still swap; there is no physical residency claim.

Accepted guest evidence: `/tmp/portable-drive-vm-ram-fallback-accepted/report.json`, with
success=true, no timeout, one successful guest marker, three passing parent tests
and all 36 expected case markers. Each child must emit exactly one completion
marker after its checks. The 27 successful-selection cases each exercise
the real formatter and FUSE helper; nine cases correctly refuse selection.
All 135 ordinary backend tests pass (62 explicit fixtures ignored), including the
existing unprivileged unwritable-backup preview refusal. Both real RAM quota/
restart/unmount fixtures and both real Btrfs backup cases pass. All-target drive
clippy with warnings denied,
targeted formatting and whitespace checks pass. Logs use
`/tmp/portable-drive-ram-fallback-` with `backend.log`, `native-ram.log`,
`verified-tests-build.log`, `btrfs.log`, `clippy.log` and `fmt.log`.

The original-baseline architecture result remains REGRESSION:
4300 clone groups, 144 cycles, average CCN 3.48, maximum 274 and duplication
7.07%. This step adds no reported hotspot, clone group or dependency cycle.
Report: `.fitness/portable-drives-ram-fallback-architecture.json`.
The other acceptance rows retain their existing scope and unfinished status.

## Mounted-image provider lifetime

Image providers previously used only their saved mount pathname. The new local
`image-mount` entity captures the backup/image path, UDisks loop object, root
device/inode/mount identity, known namespace, boot UUID and kernel unique mount
ID after successful read-only mounting. Mount and backup records publish in one
transaction. `STATX_MNT_ID_UNIQUE` (Linux 6.8+) prevents ordinary mount-ID reuse
from authorizing a replacement; unsupported/unknown identity refuses admission.
The [statx manual](https://man7.org/linux/man-pages/man2/statx.2.html) specifies
that this ID is not reused during a running system. A checked libc statx call is
needed because this workspace's rustix masks out that newer request bit.

Catalog candidates now distinguish original, file-backup and image identities.
Images require the matching runtime observation and validate the retained root
before payload admission. Missing/malformed/legacy or mismatched observation
records do not supply bytes. A held provider keeps its existing pinned-root and
file-revision checks. This closes the demonstrated image-mount replacement case;
it does not prove immutable payload bytes when metadata alone is uncertain (6.7).

Failure cleanup shares normal image retirement using the actual in-memory owner,
including a successful mount not yet published to SQLite. It attempts to persist
that mounted owner for retry, attempts cleanup even if that journal fails, and
includes journal/cleanup failures with the original error. Final loop retirement
atomically removes the runtime observation and writes the final backup state.
No public protocol/manifest schema changed and no removable-media files were added.

The real authority/image guest passes four cases on each FAT32/exFAT/NTFS source
profile. Its image case now injects an observation-publication failure after
mounting and verifies both state and losetup show no remaining mapping. Successful
admission is reloaded through another SQLite connection. Binding the same image
root over its own pathname makes new and held catalog reads return ESTALE;
removing the bind restores readable original bytes. Missing observations return
ENOMEDIUM, and changed boot/namespace/unique-ID observations return ESTALE.
Restoring the record permits reads; successful unmount removes the observation.
Report: `/tmp/portable-drive-vm-image-mount-owner-final/report.json`, with exactly
one successful guest marker, no timeout and all three four-test groups passing.

All 135 ordinary backend tests pass (60 explicit fixtures ignored), including
unique-mount/boot observation and writable-view refusal. All 21 selected host
provider cases pass. Logs: `/tmp/portable-drive-image-mount-owner-backend.log` and
`/tmp/portable-drive-image-mount-owner-providers-final.log`. Final helper/test builds,
drive all-target clippy with warnings denied, targeted formatting and whitespace
checks pass; logs use the same prefix with `helper-build.log`, `tests-build.log`,
`clippy.log` and `fmt.log`. No host mounts, attached media or live daemon were used.

The original-baseline architecture result remains REGRESSION: 4300 clone groups,
144 cycles, average CCN 3.48, maximum 274 and duplication 7.08%. This step adds
no clone group or dependency cycle. The existing mount_image hotspot grows from
22 to 24 due to retained failure cleanup; resolve stays at 25. Observation helpers
remain below the hotspot threshold. Report:
`.fitness/portable-drives-image-mount-owner-architecture.json`.
Item 6.8 remains Partial for source-root aliases, broader concurrent-provider and
interrupted cleanup/recovery coverage. The full accepted plan remains unfinished.

## Lookup-time mount boundaries

The regression fixture first reached a foreign catalog's payload-open handler
and received ENOMEDIUM before Root rejected the mount. The pre-fix guest report
is `/tmp/portable-drive-vm-no-xdev-negative/report.json` (expected failure on all
three boot profiles). This established that a final-file mount check after
open could recurse into a provider's own single-threaded catalog server.

Root now shares one descriptor-relative O_PATH child lookup using openat2 with
BENEATH, NO_SYMLINKS and NO_XDEV. Directory traversal, final metadata and content
inputs all use it. Kernel EXDEV is preserved before foreign getattr/open hooks;
guarded content reopening uses the retained pin, with the existing final
mount/device check retained. Leaf symlink metadata remains available but content
inputs explicitly require regular files. Linux 5.6+ openat2 support is required;
unsupported calls fail without a weaker fallback. No persisted format changes.

The guest test uses actual FAT32/exFAT/NTFS source roots and a separate catalog
helper. It checks file and directory binds, partial catalog coverage retaining
EXDEV, and a catalog file bound into its own real backup provider. The recursive
read fails promptly with ENOMEDIUM while metadata stays usable, and removing the
bind reveals the untouched backup bytes. Consolidated native cases retain
same-device, cross-device and symlink-inode binds, original source bytes and
backup refusal. Their shared errno assertion is reused from the existing catalog
tests; the guest mount owner is reused without another cleanup implementation.

Validation includes 133 ordinary backend tests (60 explicit fixtures ignored),
21 selected host provider tests, both Btrfs fixtures, the source-read trace with
its positive control, 15 native/catalog cases per source format and four
authority/image cases per format. Accepted logs use `/tmp/portable-drive-no-xdev-`
with `backend-accepted.log`, `providers-accepted.log`, `btrfs-final.log`,
`capture-trace-final.log`, `clippy-final.log` and `fmt-final.log`. Guest reports:
`/tmp/portable-drive-vm-no-xdev-native-coverage/report.json` and
`/tmp/portable-drive-vm-no-xdev-authority-verified/report.json`.
An earlier broad native filter selected authority-only tests without their
services; `/tmp/portable-drive-vm-no-xdev-native-accepted` is rejected evidence.

The original-baseline architecture comparison remains REGRESSION, with unchanged
4300 clone groups, 144 cycles, average CCN 3.48, maximum 274 and duplication
7.08%. Shared assertions and consolidated bind scenarios removed the two initial
extra test clones. Report: `.fitness/portable-drives-no-xdev-architecture.json`.
Items 1.6 and 6.8 remain Partial: source-root admission/replacement aliases,
image-mount lifetimes and the remaining provider matrix are still unfinished.

## Verified backup fingerprints during catalog capture

Capture optionally imports existing SHA-256 fingerprints from the current
completed file backup. The lookup is bounded to the drive's current file version;
it does not load or scan all backup history. Drive/evidence, expected manifest
location, captured source-root device/inode, regular-file kind and the complete
per-entry revision must agree. Invalid/missing hashes are not imported.

Precise stored timestamps alone do not qualify. Both collection and capture must
support queried change timestamps: the conservative current allowlist requires
Linux 7 or later and an observed ext4/Btrfs/XFS/tmpfs driver. Collection records
this provenance in the checksummed manifest; missing/false legacy observations
remain ineligible. A zero fractional ctime is also rejected per entry to exclude
coarse/legacy inode observations. The kernel's
[multigrain timestamp documentation](https://docs.kernel.org/7.2/filesystems/multigrain-ts.html)
describes the queried-change mechanism. The v7.0
[ext4](https://raw.githubusercontent.com/torvalds/linux/v7.0/fs/ext4/super.c),
[Btrfs](https://raw.githubusercontent.com/torvalds/linux/v7.0/fs/btrfs/super.c),
[XFS](https://raw.githubusercontent.com/torvalds/linux/v7.0/fs/xfs/xfs_super.c) and
[tmpfs](https://raw.githubusercontent.com/torvalds/linux/v7.0/mm/shmem.c)
registrations opt in through FS_MGTIME. This admission does not make capture an
atomic payload snapshot or qualify FAT32, exFAT, NTFS, FUSE or network drivers.

The existing publication validator now supplies the shared manifest reader.
Checksum, SQLite queries, header validation and before/after revision checks
retain one original file descriptor. Replacing its pathname cannot retarget the
callback. Enrichment uses the remaining capture time and catalog byte budget,
bounded cursor pages and one transaction before releasing final database headroom.
Corruption, replacement, unsupported provenance, oversized input or a late failed
row rolls back imported hashes while preserving the ordinary metadata catalog.
Cancellation still aborts capture; rollback errors are not hidden.

No source payload hashing was added to inventory. Current- and late-rule selection
also share the existing paginated exclusion visitor, retaining each caller's
transaction. This removes the duplicate rule filter and leaves capture CCN 15.
The optional collection fact uses existing manifest version 1 and catalog version
2 fields; no wire/schema version changes and no removable-media marker files.

Validation against the final test executable:

- 132 ordinary backend tests pass, with 60 explicit fixtures ignored:
  `/tmp/portable-drive-catalog-hash-tracking-backend-final.log`.
- Five hash/manifest cases pass, including changed bytes preserving size/mtime,
  changed source ctime, corrupt/wrong-root/wrong-evidence/oversized/legacy input,
  transaction rollback, retained descriptor/name replacement and cancellation/time
  admission: `/tmp/portable-drive-catalog-hash-tracking-host-accepted.log`.
- An explicitly run strace fixture passes with actual imported hashes: no source
  payload reads during capture, and an intentional control read is detected.
  `/tmp/portable-drive-catalog-hash-tracking-trace-accepted.log`; raw traces:
  `/tmp/portable-drive-catalog-hash-source-trace-{false,true}.log`.
- Twenty-one real FUSE/provider cases and both real Btrfs version fixtures pass:
  `/tmp/portable-drive-catalog-hash-tracking-providers-final.log` and
  `/tmp/portable-drive-catalog-hash-tracking-btrfs-final.log`.
- The disposable native guest passes 15 cases each on FAT32/exFAT/NTFS3, including
  a saved backup hash that is correctly not promoted on these source drivers:
  `/tmp/portable-drive-vm-catalog-hash-tracking-native/report.json`.
- The authority/image guest passes four cases per filesystem, with the real
  UDisks/PolicyKit and mounted image/catalog flows:
  `/tmp/portable-drive-vm-catalog-hash-tracking-authority/report.json`.
- Both guest reports have success=true and exactly one successful guest marker;
  neither timed out. No host mounts or attached user media were used.
- Backend/helper builds, all-target drive clippy with warnings denied, targeted
  Rust formatting and diff whitespace checks pass. Logs:
  `/tmp/portable-drive-catalog-hash-tracking-helper-build.log`,
  `/tmp/portable-drive-catalog-hash-tracking-clippy-final.log` and
  `/tmp/portable-drive-catalog-hash-tracking-fmt-final.log`.

The final architecture comparison against `pre-portable-drive-services` remains
REGRESSION: 4300 versus 4289 clone groups, 144 versus 143 cycles, average CCN
3.48 versus 3.44, unchanged maximum 274 and duplication 7.08% versus 7.30%.
This step adds no reported clone group or high-complexity function; branch-wide
cleanup remains required. Compact report:
`.fitness/portable-drives-catalog-hash-reuse-architecture.json`.

Item 6.7 remains Partial. Sync hashes, older enrichment candidates, uncertain
revision policy and cross-driver precision need further implementation/evidence.
Large hash-checked opens also remain part of the responsiveness work in 1.5.
This checkpoint does not claim the rest of the accepted plan is complete.

## Catalog inode and directory-cookie correctness

Regression tests reproduced three defects before the fix: negative SQLite IDs
were accepted as virtual inodes, an out-of-range inode panicked during signed
subtraction, and actual kernel directory entries reported the root inode as the
parent of `a/b` instead of the captured inode of `a`. All three failures are in
`/tmp/portable-drive-catalog-inodes-negative.log`. The retained pre-fix helper is
`/tmp/little-clip-catalog-parent-inode-helper`, SHA-256
`12f4107cc06a3cc4ce690dcb13b6eb249a2b41f9991b57a022705fcbeb184610`.

One checked row-to-inode conversion now serves lookup and directory pages. It
keeps the existing positive-rowid-plus-two representation, reserves the root and
directory-cookie prefix, and refuses values outside Linux's signed seek range.
Unknown/reserved/out-of-range incoming inode IDs have no row and cannot wrap into
negative SQLite IDs or poison the owner mutex. Negative page offsets return
EINVAL. The metadata owner resolves directory paths to captured directory inodes;
a missing, excluded or non-directory parent returns EIO rather than inventing a
root association. The protocol adapter uses that owner for the `..` entry.
No persisted format or valid existing inode mapping changes.

The kernel boundary is verified directly, rather than inferred from a cast:
an entry with the largest valid signed cookie appears exactly once, stat and
directory enumeration agree on its inode, and enumeration resumes to EOF.
An overflowing row produces EOVERFLOW for lookup and listing while another valid
entry remains accessible. Root, one-level and deeper `.`/`..` entries match their
actual captured directory/parent inodes. Pure cases also cover all reserved IDs,
signed extremes, missing/non-directory parents and the negative-offset error.

Validation:

- 126 ordinary backend cases pass, with 58 explicit fixtures ignored:
  `/tmp/portable-drive-catalog-inodes-backend-final.log`.
- Twenty-one selected provider/catalog cases pass, including all five new inode
  cases, in `/tmp/portable-drive-catalog-inodes-provider-final.log`. These retain
  the previous signed-time, type/link, read-only, partial-listing and held-provider
  checks. The guest-only device-node case is excluded from the host selection.
- Current in-process metadata-only and legacy-reader/redaction checks pass in
  `/tmp/portable-drive-catalog-inodes-inventory-final.log` and
  `/tmp/portable-drive-catalog-inodes-redaction-final.log`. Inventory still opens
  zero file payloads.
- Backend/helper builds, all-target drive clippy with warnings denied, targeted
  formatting and diff checks pass. Logs use `/tmp/portable-drive-catalog-inodes-`
  with `accepted-build.log`, `accepted-helper.log`, `clippy-final.log` and
  `fmt-final.log`. The tested helper SHA-256 is
  `3ef5c041b026af194415e4fa99f504bad8a89d19f72b95b160a63699ed6ae77f`.

Architecture remains REGRESSION against the original full-feature baseline, with
4300 versus 4289 clone groups and 144 versus 143 cycles, unchanged from the prior
checkpoint. Duplication is 7.09% versus 7.30%, average CCN 3.48 versus 3.44, maximum
274 unchanged. Directory-parent resolution belongs to the existing metadata owner
and is tested independently; the protocol callback stays at CCN 14, its inverse
directory lookup at 5, and the checked mapping at 3. Page enumeration remains at
15. Valknut additionally flags the necessary readdir entity, without a new
excessive-CCN function or clone group. Selected results are retained in
`.fitness/portable-drives-catalog-inodes-architecture.json`.

Combined with the preceding real-mount type/time/read-only and rendered checks,
this completes the FUSE implementation requirement in item 6.6. Matching-provider
uncertainty, the broader provider replacement/concurrency matrix, other plan items
and the full goal remain unfinished.

## Catalog types and inert special-file metadata

The original mode bits identify FIFO, socket, character-device and block-device
entries independently of their names. The shared core catalog-status protocol
now exposes those typed observations, and Files retains them while disabling
payload-format classification. The mounted representation deliberately remains
an inert regular-file metadata placeholder: open returns EOPNOTSUPP rather than
producing an empty successful file or activating a kernel pipe/device. Original
file types remain available in the saved record, rather than being silently
reported as ordinary source files. A real FIFO mode would select the kernel's
pipe operations and bypass the catalog's payload callbacks; the primary kernel
sources are linked in `docs/portable-drives-dev.md`.

Catalog scans now distinguish deliberately unread special-file payloads from
missing metadata. A fully inventoried special entry does not make a metadata-only
capture incomplete. Ordinary backup/sync scans retain their unsupported-special
warning. Optional `special_device` preserves the captured raw device number for
character/block nodes; older records have None, without inventing device zero.
Normal file records omit this field and retain their existing representation.

`system.little-clip.catalog.entry` supplies the lossless saved entry as bounded
JSON (maximum 64 KiB, E2BIG for oversized records). It works independently of
newer directory/source coverage fields. Linux permits this metadata-only system
attribute on a symlink itself, whereas it rejects user attributes on symlinks
before calling FUSE. This preserves inspection of blocked absolute, escaping
and uncaptured link targets without following them. Relative links that resolve
to the catalog root now work; cyclic links retain normal ELOOP behavior.

Files uses its shared entry-icon selection for special metadata, and both preview
admission and painting bypass content caches for these entries. The first dark
render passed its text observations but exposed generic folder icons; it is
retained under `/tmp/portable-drive-catalog-types-dark-initial/` and is not used
as final visual acceptance. The preview regression test proves that a saved
special entry named like a MIDI file does not admit a content job or allocate a
preview identity. Ordinary files carrying the same status xattr remain ordinary
because core first verifies the owned FUSE mount identity.

The expanded real-mount mutation fixture checks twenty-two namespace, data,
permission, ownership and xattr calls, including descriptor variants, FIFO/node
creation and both rename flags. Each returns EROFS and the original and backup
bytes remain unchanged. Read-only descriptor truncation, positioned writes and
allocation retain Linux EINVAL/EBADF admission errors.

Validation:

- 123 ordinary backend cases pass, with 56 explicit fixtures ignored, in
  `/tmp/portable-drive-catalog-types-backend-final.log`. Sixteen selected provider
  cases, including the real-mount metadata/type/link/mutation fixtures, pass in
  `/tmp/portable-drive-catalog-types-provider-accepted.log`. The guest-only node
  test is explicitly excluded from that host selection.
- The isolated guest device-node case passes in
  `/tmp/portable-drive-vm-catalog-types-devices-accepted/report.json`, with both
  success=true and its successful guest marker. It creates only owned temporary
  character/block nodes on guest tmpfs and never opens the originals for I/O.
  The existing filesystem harness invokes it in each of its three phases; this
  does not claim that FAT/exFAT/NTFS support Unix device nodes.
- Two core catalog protocol/ordinary-source tests pass in
  `/tmp/portable-drive-catalog-types-core-final.log`; nine Files preview cases
  pass in `/tmp/portable-drive-catalog-types-previews-accepted.log`.
- Dark and light private-desktop runs each pass four observations in
  `/tmp/portable-drive-catalog-types-{dark,light}-accepted/report.json`. Final
  screenshots were visually inspected: metadata icons and type labels remain
  readable, root-link navigation returns the same contents, and refused pipe
  directory navigation preserves the listing and visible notice actions.
- Helper/app/fixture builds, affected all-target clippy with warnings denied,
  targeted Rust formatting, Python compilation and rustdoc generation pass.
  Logs use `/tmp/portable-drive-catalog-types-` with `final-accepted-build.log`,
  `accepted-ui-build.log`, `clippy-accepted.log`, `fmt-final.log` and
  `rustdoc-final.log`. The generated special-kind/status/attribute API pages
  contain the expected rendered descriptions. The tested helper SHA-256 is
  `12f4107cc06a3cc4ce690dcb13b6eb249a2b41f9991b57a022705fcbeb184610`.

The full-feature architecture comparison remains REGRESSION against the original
baseline: clone groups 4300 versus 4289, cycles 144 versus 143, duplication 7.09%
versus 7.30%, average CCN 3.48 versus 3.44, maximum 274 unchanged. This checkpoint
adds no clone group after sharing fixture preparation and inert-open assertions.
The two flagged preview clones are existing fragments: local jscpd checks against
`e7742aa0` retain the same fragment hash `39e9795c7d7e818f` before and after.
Shared entry-icon reuse keeps preview painting at CCN 15. The bounded symlink
validation callback has CCN 13; Valknut newly flags that necessary path-validation
entity after the root-link case was added. Selected findings and local clone
report paths are retained in `.fitness/portable-drives-catalog-types-architecture.json`.

The inode checkpoint above completes item 6.6's parent/offset handling.
Provider uncertainty/concurrency, the final architecture gate and the full goal
remain open.

## FUSE timestamp projection and bounded protocol upgrade

A separate-process real-mount regression test reproduced an upstream fuser 0.14
wire conversion error: source `(-2 seconds, 250000000 nanoseconds)` was presented
as `(-1, 750000000)`. The retained failing helper is
`/tmp/little-clip-catalog-fuser014-helper`, SHA-256
`75a9e686c32a86565c82eeaed1d063872137a33344dbe8e8c0788d3f5e018b67`;
the original failure is recorded in `/tmp/portable-drive-catalog-time-negative.log`.
The final current test executable also fails against that retained helper in
`/tmp/portable-drive-catalog-fuser-old-negative-final.log`, confirming the same
assertion distinguishes the old and upgraded helper.

The drive helper now uses upstream fuser 0.18's corrected signed conversion.
The unrelated fuse-binwalk dependency retains its existing fuser 0.14 version.
The typed protocol adapter reuses the existing catalog, SQLite owner, held
providers and checked `backup::time` conversion. Its mutex satisfies the new
library's `Sync` callback contract; one configured request thread preserves the
existing ownership and admission model. Production and in-process tests share
the same mount configuration. The mount advertises a 1 MiB maximum read, matching
the existing request allocation bound, and retains the 128-handle limit.

Attribute projection now returns `EOVERFLOW` for invalid saved nanoseconds,
capture/redaction seconds outside the signed range, and redaction-revision
addition overflow. It does not fabricate a substitute date or rely on upstream
saturation. Original modification dates and virtual redaction ctime keep their
separate meanings. No catalog/database format changes are required.

Validation:

- 120 ordinary backend cases pass, with 53 explicit fixtures ignored, in
  `/tmp/portable-drive-catalog-fuser-backend-final.log`.
- Eleven provider/metadata cases pass in
  `/tmp/portable-drive-catalog-fuser-provider-final.log`. These include six actual
  helper/legacy-helper cases: exact negative and positive fractional dates,
  corrupt saved nanoseconds returning EOVERFLOW while other entries remain
  accessible, multi-megabyte sequential/offset reads, thirteen mutation calls
  returning EROFS, old-schema helper refusal, partial listings and provider
  replacement. The ordinary cases also check root/revision overflow without
  panic. The mutation test verifies both original and backup bytes after all
  attempted writes; read-only descriptor truncation/write return EINVAL/EBADF.
- Both migrated in-process metadata-only/redaction-reader fixtures pass in
  `/tmp/portable-drive-catalog-fuser-inprocess-final.log`. Metadata inventory
  still performs zero payload opens.
- Four real partition/authority cases per FAT32, exFAT and NTFS3 source pass
  (twelve total), including catalog payload reads through mounted images:
  `/tmp/portable-drive-vm-catalog-fuser-native-final/report.json`. The report
  contains success=true and the successful guest completion marker, and each
  filesystem's four-case result is present in `guest.log`.
- Helper/backend builds and all-target drive clippy with warnings denied pass;
  logs use `/tmp/portable-drive-catalog-fuser-` followed by `new-build.log`,
  `helper-build.log`, `clippy-final.log` and `fmt-final.log`. The tested current
  helper SHA-256 is
  `2611b96641ee8a3e708d21e17b7150195ca20d56b376e40ff3cde4eb44a27ddf`.

The full-feature architecture comparison still reports REGRESSION against
`pre-portable-drive-services`: 4300 clone groups versus 4289 and 144 cycles versus
143, unchanged from the preceding checkpoint. Duplication is 7.09% versus 7.30%,
average CCN 3.48 versus 3.44, maximum 274 unchanged. The new protocol adapter and
metadata tests add no reported hotspot. Selected evidence is retained in
`.fitness/portable-drives-catalog-time-architecture.json`. File-type fidelity,
remaining mutation calls, uncertain provider equivalence and full final gates
remain open; this checkpoint does not complete item 6.6 or the full goal.

## Typed catalog coverage and source precision

New version-2 catalog databases retain per-directory direct-listing and subtree
coverage, typed failure stage/reason/errno, the captured Drive, and core's existing
source mount/namespace identities. These are dated observations, never payload
access authority. Raw paths, sizes, modes/types and timestamp seconds/nanoseconds
remain unchanged. Modification-time storage resolution is a separate fact for
verified kernel FAT, exFAT and NTFS3 mounts; unrecognized and FUSE drivers remain
unknown. The descriptive precision field never loosens provider revision/hash
checks. The driver sources are linked in `docs/portable-drives-dev.md`.

The shared scanner now owns depth-bounded frames, a 128-entry transactional batch,
progress and the final coverage report. Catalog directory completion is written
only after child rows commit and the retained directory identity is confirmed.
Unreadable roots/directories and replaced directory objects remain incomplete.
Unfinished records inherit the global entry/byte/time/database stop reason, while
an earlier direct diagnostic is retained. Configured exclusions stay separate
from depth limits; a depth-limited folder remains a partial directory. Ordinary
sync/backup scans retain their existing batch policy and persisted entry shape.

The FUSE server exposes bounded JSON in `user.little-clip.catalog.details` and
labels incomplete folders separately from Not catalogued boundaries. Exhausting
an incomplete listing returns EIO after its known entries; an unknown child of
that directory returns EIO instead of claiming absence. A completed parent's
missing child still returns ENOENT, and a captured empty directory lists normally.
Directory pages use the existing rowid inode/offset scheme with a new ordinary
SQLite `(scan,parent)` index and a rowid range predicate. A 1,028-name test proves
stable raw names/inodes/offsets across pages, and EXPLAIN confirms a rowid seek
without a temporary directory-wide sort. No payload opens occur in that test.

The version gate prevents old helpers from silently ignoring the new incomplete
listing semantics. The current helper still accepts version-1 catalogs with
unknown details. Ordinary drive state and backup manifests stay at version 1.
A retained version-1 helper refuses a new catalog before mounting; the tested
binary is `/tmp/little-clip-catalog-schema1-helper` (SHA-256
`92c27944ff0a7d825840db34abe1cf11d4d80912848348c86efd536f3f640057`).

Metadata redaction removes descendant entry diagnostics with the original rows,
clears the boundary's old coverage and updates retained ancestor/root coverage.
Capture dates and redaction revisions keep their existing separate meanings.
The source identity record contains no descendant-name inventory. New summary
messages avoid copying per-path failure names into retained ancestor summaries.

Validation:

- 119 ordinary backend cases pass, with 50 explicit native/scale fixtures ignored:
  `/tmp/portable-drive-catalog-coverage-backend-accepted.log`. Seven new host cases, together with the existing database-cap case,
  cover directory completion, labels versus observed mount type, original dates,
  raw-name failures/legacy unknowns, actual EACCES as an ordinary user, root/depth/
  entry/database coverage, multi-page reads, directory replacement, and redaction.
- Core catalog compatibility/ordinary-source protection tests pass two cases;
  Files drive logic passes fourteen. Selected all-target clippy, app/helper build,
  formatting and Python compilation pass. Logs use the
  `/tmp/portable-drive-catalog-coverage-` prefix with `core-final.log`,
  `files-accepted.log`, `clippy-accepted.log`, `ui-build-accepted.log` and
  `fmt-accepted.log`.
- Three separate-process helper cases pass in
  `/tmp/portable-drive-catalog-coverage-fuse-current.log`: old-helper refusal,
  partial-listing metadata/EIO/ENOENT including core inventory errors, and retained
  provider/stale-handle behavior. The first partial fixture passed its checks but
  failed when its second mount reused an existing directory; mount paths now
  include the catalog ID. That failed run is not counted as acceptance.
- Fifteen native cases per FAT32/exFAT/NTFS3 source (45 total) pass in
  `/tmp/portable-drive-vm-catalog-coverage-native-final/report.json`. These verify
  observed driver precision and exact source modification fields alongside prior
  backup/sync/safety coverage. The twelve image/read-only authority cases also pass:
  `/tmp/portable-drive-vm-catalog-coverage-authority-final/report.json`. Both real
  Btrfs cases remain green in `btrfs-final.log` with the checkpoint log prefix.
- The million-file fixture passes in
  `/tmp/portable-drive-catalog-coverage-scale-final.log`: excluded traversal takes
  about 0.0022 seconds, a 1,000-entry limited capture about 0.060 seconds, its
  database is 561,152 bytes, and peak process RSS is about 13 MiB. This is process
  memory, not the fixture's kernel/tmpfs allocation.

Rendered verification distinguishes Partial catalog, Not catalogued and actual
empty folders. The first status layout adjustment put controls below the visible
dock; the final layout reserves actions first, wraps text in its own left-aligned
column and skips an empty pending row. It shares the existing status presentation
with retained notices. Tests verify actual Retry/Dismiss captions before clicking,
using bounded button-interior OCR because full-window OCR omits small bordered
controls. Earlier failed visual/OCR runs remain under the preceding checkpoint
log names rather than being counted as passes.

Final dark/light coverage runs each pass five observations, including verified
Retry and Dismiss clicks, in
`/tmp/portable-drive-catalog-coverage-actions-{dark,light}-accepted/report.json`.
Dark/light exclusion-boundary runs each pass three observations in
`/tmp/portable-drive-catalog-boundary-actions-{dark,light}-accepted/report.json`.
Both final layouts were visually inspected: controls remain visible, text stays
in its own column, and the alert icon does not overpaint the message.

The full-feature architecture result remains REGRESSION against
`pre-portable-drive-services`: 4300 clone groups versus 4289, reported cycles
144 versus 143, duplication 7.10% versus 7.30%, average CCN 3.48 versus 3.44,
and maximum 274 unchanged. This checkpoint adds no clone group or new hotspot
relative to `2e7191ae`. Shared fixture preparation removes its first two new
clones. Catalog capture falls from CCN 18 to 16, and the old monolithic scan's
CCN 30 is replaced by cohesive traversal, commit and report methods at or below
15. Existing provider resolution remains unchanged. Selected fields are retained
in `.fitness/portable-drives-catalog-coverage-architecture.json`.

Item 6.1 is complete, and the inode checkpoint completes item 6.6. Items 6.5,
6.7–6.8 and the final architecture/workspace gates remain open. This coverage
checkpoint alone does not establish full catalog type/time fidelity,
cross-driver provider equivalence or the complete interrupted-device matrix.

## Selectable read-only file collection

File-backup reviews now offer **Temporarily mount read-only for collection**;
`clipctl drives backup DRIVE --read-only` and `start-backup TOKEN --read-only`
select the same policy. Live file collection remains the default. The new
`ReadOnlyBackup` / `StartReadOnlyBackup` wire commands fail on older daemons;
adding an optional field to the old command would allow older serde consumers
to ignore it. Existing live/image request bytes remain unchanged, including
request-identity fingerprints. An image review is rejected without consuming its
token. The file-tree and checksummed SQLite manifest format is unchanged.

The existing retained partition worker now owns enrolled preflush, ordinary
unmount, UDisks read-only mount and confirmation. Device lifetime, namespace and
strong root guards are reused. A descriptor-free owned-mount observation retains
only cleanup authority and scheduling scope. The bulk worker owns the admitted
read-only source pin; both worker and coordinator release content pins before
accepted cleanup can unmount it. Restoration preserves the original access mode,
retains results through cancellation, refuses a replaced collection view and
reports restoration errors separately from a completed backup. Live compensation
still runs its identity checks when a checkpoint write fails; journal-open or write failure
cannot erase completed bytes or suppress an otherwise owned restoration.

Durable phases include read-only mount admission/confirmation, file collection
and file publication. Recovery discloses the last observed mount and possible
authority effects without replaying mount operations after restart. This policy
does not preserve arbitrary original mount-option overrides. Full interruption,
physical hotplug and desktop password-agent coverage remain required.

Six host tests cover false read-only inventory, declined authority, cancellation
during accepted unmount, request binding and image-review ownership, interrupted
journals without authority replay, and retained live compensation after journal
failure. Two guest tests use actual UDisks/PolicyKit mounts: busy readers refuse
admission; normal and originally-read-only collection preserve bytes and access
mode; cancellation after an accepted read-only mount restores access without
copying; cancellation during final restoration retains the completed backup.
An unrelated pair remains responsive during the held authority reply. These run
beside the two existing image-authority cases on FAT32, exFAT and NTFS3: twelve
harness cases pass in
`/tmp/portable-drive-vm-read-only-command-authority-compensation-final/report.json`. The native
fifteen-case filesystem matrix also passes on all three formats (45 cases):
`/tmp/portable-drive-vm-read-only-command-native-final/report.json`.

The initial combined guest rerun found a fixture assumption that UDisks remounts
must retain `/work/media`. The fixture now separates captured partition facts
from verification of the initial mount, then resolves the observed current
mount. A later run failed image-provider mounting because the test executable's
inferred helper path points into `target/debug/deps`; the runner now supplies
`LITTLE_CLIP_DRIVE_MOUNT_HELPER` explicitly. Neither failure was counted as
acceptance or resolved by relaxing production checks.

Backend tests pass 112 cases with 48 explicit fixtures ignored; core protocol
and compatibility tests pass five, CLI flags one, Files drive logic fourteen,
and real Btrfs two. Selected all-target clippy passes with warnings denied.
Logs use `/tmp/portable-drive-read-only-command-` with `backend-final.log`,
`core-final.log`, `cli-final.log`, `files-final.log`, `btrfs-final.log` and
`clippy-final.log`.

The full-feature architecture gate remains REGRESSION: clone groups 4300 versus
4289 and reported cycles 144 versus 143; duplication 7.10% versus 7.30%, average
CCN 3.48 versus 3.44 and maximum 274 unchanged. This checkpoint adds no clone
group relative to the previous commit. Reusing admitted-source validation reduces
`start_background` CCN from 22 to 19; `partition_plan` remains 22. New worker and
read-only lifecycle methods stay at or below 15. Selected fields are retained in
`.fitness/portable-drives-read-only-mode-architecture.json`. Item 4.3 remains
Partial for its broader fidelity/consistency and authority/recovery matrices.

Validation at this checkpoint:

- Backend: 112 passed, 48 explicitly ignored fixtures;
  `/tmp/portable-drive-read-only-command-backend-final.log`.
- Five core protocol/configuration tests, one CLI parsing test and fourteen
  drive-UI logic tests pass (`core-final.log`, `cli-final.log`, `files-final.log`
  with the same `/tmp/portable-drive-read-only-command-` prefix).
- The private authority guest passes four cases on each of FAT32/exFAT/NTFS3
  (twelve total, including six read-only collection cases):
  `/tmp/portable-drive-vm-read-only-command-authority-compensation-final/report.json`.
  Existing imaging, authorization denial and image/catalog providers are retained.
- The native filesystem matrix passes fifteen cases per filesystem (45 total):
  `/tmp/portable-drive-vm-read-only-command-native-final/report.json`.
  Both real Btrfs delta/link-group cases pass in
  `/tmp/portable-drive-read-only-command-btrfs-final.log`.
- Dark and light private-compositor runs each pass twenty rendered observations
  in `/tmp/portable-drive-read-only-command-review-{dark,light}-final/report.json`.
  Both read-only dialogs were inspected for legibility and clipping. The flow
  selects and cancels read-only review, then starts a fresh live file backup and
  cancels image review. Host authorization is never invoked by that UI fixture;
  actual read-only collection is exercised inside the authority guest.
- Affected-package all-target clippy with warnings denied, formatting, helper/app
  build and Python compilation pass; logs share the checkpoint prefix.

The first draft exposed the old-daemon field-ignoring hazard before commit and
was replaced with distinct commands. The test initially expected fake image
authority to succeed after validating review retention; its assertion now checks
the fixture's intended authorization denial. Earlier guest fixture/helper-path
setup failures are retained under the preceding `read-only-mode` log prefix;
only successful complete reports above count as native evidence.

Architecture remains REGRESSION for the full feature: 4300 clone groups versus
baseline 4289, duplication 7.10% versus 7.30%, average CCN 3.48 versus 3.44,
maximum 274 and reported cycles 144 versus 143. This checkpoint adds no clone
group or new hotspot over the preceding committed source guard. Shared source
admission reduces `start_background` CCN from 22 to 19; `partition_plan` stays
22. New collection/worker methods remain at or below 15. The bulk Worker owns
its inputs instead of extending one large closure, and reuses the existing
partition authority, cancellable delivery, source guards, manifests and backup
publication. Selected fields are retained in
`.fitness/portable-drives-read-only-mode-architecture.json`. Full-feature
regression remediation and final workspace gates remain open. Item 4.3 stays
Partial for the wider fidelity/mount/interruption acceptance matrix.

## Read-only source guard

Core mount inventory now retains separate per-mount and backing-superblock
read-only observations. Discovery incorporates either fact into drive access
status. These are additive live observations; persisted path, storage and
namespace identities are unchanged. The guarded source constructor can require
read-only collection. It validates the retained mount identity/namespace,
descriptor filesystem flags and the matching mount's read-only superblock.
Existing root validation repeats this condition throughout inventories and
payload/metadata collection. A final source check precedes publication, including
after Btrfs sealing. The manifest records the enforced consistency policy.
Ordinary roots keep their prior live-collection behavior.

A read-only bind view over a writable superblock cannot establish this stronger
precondition. The native guest creates that exact case, verifies the view's
read-only descriptor flag and refuses the stronger guard, while separately
proving ordinary file backup still succeeds through the view. It then makes
the filesystem read-only, completes a guarded backup and verifies its manifest
policy/header checksum. A second collection deliberately restores write access
after fingerprint capture; validation fails, source bytes remain intact and
only the previous completed version/current reference remains registered.

All fifteen cases pass on each native FAT32, exFAT and NTFS3 mount (45 total):
`/tmp/portable-drive-vm-read-only-source-native-final/report.json`. The first run
exposed fixture remount dispatch to the exFAT FUSE helper and failed rather than
counting it as acceptance. The shared owned guest mount fixture now requests
internal kernel remounts, preserving its captured mount identity; no host mount
or attached device is changed. It also retains existing symlink/file-bind cleanup.

Backend tests pass 106 cases with 46 explicit fixtures ignored:
`/tmp/portable-drive-read-only-source-backend-final.log`. Two core mount-parser
cases pass, including distinct view/superblock flags and existing raw names:
`/tmp/portable-drive-read-only-source-core.log`. Both real Btrfs cases remain
green: `/tmp/portable-drive-read-only-source-btrfs-final.log`. Selected all-target
clippy and affected-crate formatting pass with the
`/tmp/portable-drive-read-only-source-` prefix (`clippy-final.log`, `fmt-final.log`).

Architecture remains REGRESSION for the full feature: 4300 clone groups versus
baseline 4289, duplication 7.11% versus 7.30%, average CCN 3.48 versus 3.44,
maximum 274 and reported cycles 144 versus 143. There is no additional clone or
new source-guard hotspot. The existing backup entrypoint adds two complexity
points (32 to 34) for the consistency policy and pre-publication source check.
Selected fields are retained in `.fitness/portable-drives-read-only-source-architecture.json`.
This is backend preparation for item 4.3, which remains Partial. Selecting the
mode and owning flush/unmount/read-only mount/collection/restoration through the
daemon, review/CLI controls and their authorization/cancellation/recovery
acceptance remain required; no new rendered UI acceptance is claimed.

## Reusing completed aliases during collection

Collection now looks up source device/inode groups in the current manifest's
existing disk-backed index before writing another alias payload. It selects
only entries whose revision and metadata records have already committed in this
collection. The shared group validator checks captured revision, hash/link target,
attributes and coverage, then verifies the retained candidate's bytes. Divergent
source revisions retain bounded failure behavior; replaced/corrupt candidates
stop publication. This reuses the relationship installer and final coverage pass,
without a second cache or another persisted source representation.

The installer supports both an existing pinned destination and an absent name.
Existing destinations must retain their captured revision through staging;
absent names use atomic no-overwrite installation. Parent and staging handles
remain held through installation. Link capability failures fall back to the
ordinary full copy, with the existing final pass reporting lost relationships.
The final pass still checks payloads, relationships and partial source coverage.

Ordinary nested-alias tests now assert one payload's bytes written in each
independent version. The attribute-only retry case also includes an alias and
proves recollection retains one write and a shared final inode. A new fault case
replaces the completed staging candidate with different bytes before another
alias: backup fails, the previous manifest/current references remain valid, and
source bytes remain intact. Backend tests pass 105 cases with 45 explicit
fixtures ignored: `/tmp/portable-drive-backup-link-reuse-backend-final.log`.

Both real Btrfs cases pass with new assertions that linked first/edited versions
write one payload, while old versions and later source splits stay independent:
`/tmp/portable-drive-backup-link-reuse-btrfs-final.log`. The native module passes
fourteen cases on each FAT32/exFAT/NTFS3 mount (42 total):
`/tmp/portable-drive-vm-backup-link-reuse-native-final/report.json`. Its destination
case asserts two full payload writes on FAT32/exFAT, versus one on NTFS; the NTFS
source case also asserts one payload write and retains its attribute-drift refusal.

Selected backend/Files/daemon all-target clippy and affected-crate formatting pass:
`/tmp/portable-drive-backup-link-reuse-clippy-final.log` and
`/tmp/portable-drive-backup-link-reuse-fmt-final.log`. There is no new rendered UI
acceptance. Shared installation policy and fixture setup remove new accidental
hotspots/duplication. Architecture remains REGRESSION for the full feature, with
4300 clone groups versus baseline 4289, duplication 7.11% versus 7.30%, average
CCN 3.48 versus 3.44, maximum 274 and reported cycles 144 versus 143. This
checkpoint adds no clone group or hotspot; selected fields are retained in
`.fitness/portable-drives-backup-link-reuse-architecture.json`. Item 4.3 remains
Partial, including selectable quiescence and broader acceptance matrices.

## Hard-link relationships in file backups

Matching captured regular-file and symlink aliases now share a backup inode on
supporting filesystems. A disk-backed `backup_links` table indexes exact source
device/inode strings and raw relative paths, without a whole-tree in-memory map
or SQLite integer coercion of large unsigned identities. Group members must agree
on captured source revision, content/link target, exposed attributes, original
creation time, attribute coverage and source link count. A revision mismatch
stops publication and retains current. Access time can change from our own
inventory reads; each group uses the first inventory insertion's observation.

The installation path links the retained descriptor into an owned staging
directory, validates the existing destination, atomically installs the alias,
and verifies the installed inode and bytes. This works for held symlink inodes
without following their user referents. Cancellation and guard/install failures
stop publication. A link syscall failure retains the complete independent copy
and records its errno; all affected group paths disclose incomplete relationships.
Missing aliases are disclosed with captured versus original link counts and
never expand the selected source scope. Completed per-path facts include an
optional `hard_link_to` using core's lossless text/raw-byte path codec. Final
fidelity summaries are derived after consolidation and directory restoration.

Host regressions verify nested regular-file aliases, independent completed
versions, raw-named linked symlinks with untouched outside referents, uncaptured
aliases and changed revisions preserving the previous current version. Backend
tests pass 104 cases with 45 explicit fixtures ignored:
`/tmp/portable-drive-backup-links-backend-final.log`.

The native guest passes fourteen tests on each FAT32, exFAT and NTFS3 mount
(42 total): `/tmp/portable-drive-vm-backup-links-native-verified/report.json`.
The destination-fidelity case now verifies both aliases: FAT32/exFAT keep
independent complete files and per-path link omissions with an actual errno;
NTFS retains the shared inode. A separate native source case preserves an NTFS
group, changes only an attribute between alias collections with preserved mtime,
and verifies failure leaves the old manifest, current reference, bytes and
attributes intact. FAT32/exFAT explicitly refuse source hard-link creation;
those branches do not claim source alias support.

The retained-descriptor guest case additionally creates a new alias after
the original name is replaced, proving it links the held regular/symlink inode
and leaves replacement/referent canaries unchanged. Both metadata guest cases
pass: `/tmp/portable-drive-vm-backup-links-descriptor-final/report.json`.
Both real Btrfs cases pass in the authorized backup-testing directory, including
new version groups, independent old bytes and later source unlink/recreation:
`/tmp/portable-drive-backup-links-btrfs-final.log`.

Selected backend/Files/daemon all-target clippy and affected-crate formatting
pass (`/tmp/portable-drive-backup-links-clippy-final.log` and
`/tmp/portable-drive-backup-links-fmt-final.log`). No rendered UI acceptance was
added. Group consolidation currently stages complete independent copies first;
temporary space/write amplification is disclosed and eliminating it remains
open, alongside selectable quiescence and broader acceptance matrices.

The collection owner now coordinates its payload, obsolete-path, relationship,
directory, fidelity and flush phases. Successful entry/retry facts retain one
transactional writer. Common named-object validation and guest backup setup
remove new accidental duplication. Backup entrypoint CCN decreases from 41 to
32 and population from 18 to 13. No new hard-link hotspot or clone group remains;
4300 clones versus baseline 4289, duplication 7.11% versus 7.30%, average CCN
3.48 versus 3.44, maximum 274 and reported cycles 144 versus 143. Selected fields
are in `.fitness/portable-drives-backup-links-architecture.json`. The feature-wide
REGRESSION gate remains open; item 4.3 stays Partial.

## Backup metadata and fidelity reports

File collection now retains source metadata objects while capturing exposed
ownership, modes, access/modification dates and raw extended attributes, including
POSIX ACLs. It checks both installed contents and actual destination metadata.
Directory/root fields are restored after children, timestamps after verification
reads, with a final filesystem flush before publication. Attribute-only changes
on coarse/uncertain sources trigger the existing bounded collection retry.
Bytes installed by an earlier attempt remain included in write accounting.
Inherited/stale destination attributes are removed only after complete source
name coverage. Existing destination hard links are broken before changing fields,
so one restored path cannot silently change another path's metadata.

Each manifest has a raw-path-keyed `backup_metadata` table containing JSON source
facts and typed per-field omissions. The `DriveBackup.fidelity` summary is optional
for compatibility with older versions and images. Counts distinguish restored
paths with omissions, unique omitted fields/attribute names and incomplete source
attribute observations. The manifest header and registry summary must agree.
Attributes use bounded buffers and a per-entry budget (1024 attributes, up to
1 MiB); unavailable/uncaptured facts remain explicit. Original ctime, creation,
inode and link facts are recorded observations, not promises to reproduce those
filesystem identities. Initial access observations are retained while the inode
is unchanged. The manifest also records whether the source mount was read-only
when metadata collection began; this does not implement selectable quiescence.

Retained symlink descriptors use controlled descriptor-backed metadata views,
without following the user's link target. Guest tests replace both regular and
symlink names while descriptors remain held, then verify raw trusted attributes,
ownership and timestamps affect only the held original. Replacement and referent
canaries remain intact. A second guest test exceeds the per-entry attribute budget
and verifies complete payload plus disclosed partial metadata. Both pass in
`/tmp/portable-drive-vm-backup-metadata-descriptor-final/report.json`.

The native module now passes thirteen cases on each real FAT32, exFAT and NTFS3
guest mount (39 total):
`/tmp/portable-drive-vm-backup-metadata-native-verified/report.json`. New cases
check destination ownership/mode/date coercion and missing attributes, attribute-only
source recollection where writable attributes exist, and rejection of a symlink
inode bound from outside the selected hierarchy. FAT32/exFAT explicitly report
unavailable writable user attributes; those branches do not claim a round trip.
The first symlink-bind run correctly refused backup but failed fixture cleanup
because unmount followed the dangling referent. The fixture now unmounts only
its captured identity with `UMOUNT_NOFOLLOW`, and verifies the original portable
file reappears unchanged. Evidence is confined to the disposable guest.

The expanded real Btrfs case verifies an attribute-only third file version writes
zero payload bytes, removes the obsolete attribute and retains earlier versions'
values. Shared file/image extents and the 4 KiB image delta still pass:
`/tmp/portable-drive-backup-metadata-btrfs-final.log`. Backend tests pass 101 cases
with 43 explicit fixtures ignored. Core drive model compatibility tests pass four
cases and Files drive-controller tests pass fourteen; these are not rendered UI
acceptance runs. Logs: `/tmp/portable-drive-backup-metadata-backend-final.log`,
`/tmp/portable-drive-backup-metadata-core.log` and
`/tmp/portable-drive-backup-metadata-files-ui.log`. Selected all-target clippy and
affected-crate formatting pass with the `backup-metadata-*-final.log` prefix.

Shared manifest verification and refusal assertions remove new test duplication.
The checkpoint introduces no metadata hotspot or additional clone group over the
preceding committed checkpoint: 4300 clones versus baseline 4289, duplication
7.12% versus 7.30%, average CCN 3.48 versus 3.44, maximum 274 unchanged and reported
cycles 144 versus 143. Selected fields are in
`.fitness/portable-drives-backup-metadata-architecture.json`. The feature-wide
REGRESSION gate remains open. Item 4.3 stays Partial: hard-link preservation and
selectable quiesced read-only collection are still required.

## Final-file mount boundaries

Reviewing live collection exposed a gap in the shared `Root::input` contract.
Parent-directory traversal rejected nested mounts, but the final regular file only
received core's ordinary-content classification. A file bind-mounted from outside
the admitted root could therefore supply payload bytes for hashing/copying. The
negative guest run confirms this on all three native source formats, returning
the owned foreign file's successful SHA-256 instead of refusing access:
`/tmp/portable-drive-vm-final-file-mount-negative/report.json` and its guest log.

`Root::input` now compares the opened descriptor's device and mount ID with its
retained root before returning it to any content consumer. The check uses the
existing pinned mount identity, without another pathname lookup or routing policy.
The guest test independently binds a file from another filesystem and from the
same source filesystem outside the root; the latter proves a device-only check
would be insufficient. Both hashing and file-backup collection must refuse, no
backup may publish, and unmounting the fixture must reveal the intact original
portable file while the foreign canary remains unchanged. A small RAII fixture
unmounts only its captured mount identity; all bind operations require the existing
disposable-guest boot identity/marker and touch owned fixture paths only.

Final native evidence is
`/tmp/portable-drive-vm-final-file-mount-accepted/report.json`: all ten cases pass
on each of FAT32, exFAT and NTFS3 (30 total), including both bind variants. Existing
RAM crash/namespace/pressure cases also pass through this shared input check:
`/tmp/portable-drive-vm-final-file-mount-ram/report.json` (five guest tests). The real
Btrfs version/delta fixture still passes with old bytes and shared extents retained
(`/tmp/portable-drive-final-file-mount-btrfs.log`). Backend tests pass 95 cases with
38 explicit fixtures ignored; selected backend/Files/daemon all-target clippy and
affected-crate formatting pass. Logs use the
`/tmp/portable-drive-final-file-mount-` prefix (`backend.log`, `clippy.log`).

Architecture remains REGRESSION with no new finding from this fix and unchanged
4300 clone groups, 7.13% duplication, average CCN 3.48, maximum 274 and reported
cycles 144 versus 143. Selected fields:
`.fitness/portable-drives-final-file-mount-architecture.json`. This closes the
specific final-file payload escape; item 1.6 and the feature-wide gate remain Partial.

## Bounded live-file backup collection

File backups now enumerate metadata without hashing the entire tree in advance,
then collect each file with a fresh fingerprint immediately before its guarded
copy. The existing keyset cursor reads bounded manifest pages while successful
entries replace their original inventory rows with the revision actually copied.
Copying still uses the shared checked streaming/staging/no-overwrite mechanisms;
retry does not bypass root or namespace validation. A changed entry gets at most
three attempts, while cancellation, source type changes and root replacement
refuse collection. A failed copy with unchanged source is not repeatedly replayed.
On coarse/uncertain filesystems, an additional hash determines whether unchanged
metadata conceals changed contents before retrying a failed attempt.

The checksummed SQLite manifest records collection start/completion observations,
the per-file attempt limit, total retried entries and individual retry paths using
the existing lossless Unix path codec. Only successful revisions are published.
Continuous changes leave the previous immutable version, database current record,
filesystem current reference and old manifest intact. Backup review and completion
messages explicitly disclose per-file verified live collection rather than an
atomic source snapshot. A later source edit is not a promise to retroactively change
an already collected file or include paths added after directory enumeration.

Four new backend cases prove a successful retry with a raw non-UTF8 filename and
preserved mtime, three-attempt exhaustion, cancellation between fingerprint capture
and copy, and refusal of a file replaced by a symlink. They validate the final
manifest fingerprint against the installed bytes and source revision, and all
failed cases check both current references plus the old manifest checksum. A shared
fault-injection fixture binds edits to the existing progress callback after capture;
there is no process-global test hook or production bypass.

The disposable native guest adds the same preserved-mtime/same-size successful
retry and continuous-change bound on actual FAT32, exFAT and NTFS3 sources. The
complete native module passes nine cases on each filesystem (27 total):
`/tmp/portable-drive-vm-backup-retry-matrix/report.json` and its guest log. The real
Btrfs fixture in the explicitly authorized backup-testing directory also passes;
4 KiB data edits still allocate 256 KiB while old versions remain unchanged.
Evidence: `/tmp/portable-drive-backup-retry-btrfs-final.log`. Backend tests pass 95 cases
with 37 explicit fixtures ignored; affected-crate formatting and selected
backend/Files/daemon all-target clippy pass. The fourteen Files drive-controller tests
also pass (`/tmp/portable-drive-backup-retry-files-ui-tests.log`); this is not a new
rendered UI acceptance run. Final logs:
`/tmp/portable-drive-backup-retry-backend-final.log` and
`/tmp/portable-drive-backup-retry-clippy-final.log`.

The first architecture pass found an additional metadata-setting clone and repeated
test setup. Shared file/directory metadata application and the common fault-injection
fixture remove that accidental duplication. The backup entrypoint's CCN decreases
from 58 to 40; collection methods introduce no new hotspot. The final comparison
reports 4300 clone groups versus baseline 4289 (one fewer than the preceding
checkpoint), 7.13% duplication, average CCN 3.48, maximum 274 and reported cycles
144 versus 143. Selected fields are retained in
`.fitness/portable-drives-backup-retry-architecture.json`. The feature-wide gate
remains REGRESSION and stays open. Item 4.3 is Partial: available metadata fidelity,
explicit omission records and a selectable quiesced read-only source still need
implementation and acceptance.

## Namespace and metadata changes across abrupt daemon death

The shared guest crash lifecycle now accepts an edit and a verification callback,
so namespace-only cases do not duplicate child ownership, image-lease retirement or
recovery setup. Before publication the child seeds an existing directory and an
xattr, then fsyncs its initial state. Each independent parent makes exactly its
selected edit, kills the owned daemon and verifies the same retained image after
recovery. Open create/truncate/mtime descriptors remain held until the helper dies.
No later data write, fsync or daemon request can accidentally publish the tested edit.

The preceding helper still lost an acknowledged empty file. Negative evidence:
`/tmp/portable-drive-vm-ram-namespace-negative/report.json`. Successful mutation
callbacks now share one flush completion function, called under the existing lock.
Rename reuses this path instead of retaining its duplicate flush. The callbacks
cover creation, directory/link removal, links, permissions/ownership, truncation,
timestamps, xattrs, supported inode ioctls and allocation. Truncating open is handled
in its existing open helper. Creation flushes before allocating the returned open
handle, avoiding a leaked FUSE handle if publication fails. Failed operations keep
their original errors. Data writes retain their separate stored-prefix handling.

Inspection also found that `op_truncate` returned its successful name-lookup result
after a permission check failed. It now returns the actual operation result. An
owned immutable file supplies direct negative evidence: the previous helper falsely
reports successful truncation in
`/tmp/portable-drive-vm-ram-truncate-negative/report.json`. The patched case returns
EPERM, then retains the immutable flag and original bytes across daemon death.

Final evidence: `/tmp/portable-drive-vm-ram-namespace-accepted/report.json` and its
guest log. All five guest tests pass: data-write crash cases, the 13 namespace-only
cases, inode flags/refused truncation, available-memory pressure and underlying-tmpfs
exhaustion. The namespace matrix covers empty creation, mkdir, unlink, rmdir,
truncate, chmod, mtime, hard links, symlinks, rename, chown and xattr addition/removal.
Deletion verification stops before synchronization, preserving the product's default
union policy rather than mistaking intentional restoration for failed crash recovery.
Backing-store exhaustion may now fail at file creation itself; either creation or
subsequent growth must report ENOSPC/EIO and retain existing acknowledged edits.

Backend tests pass 91 cases with 36 explicit fixture entrypoints ignored. Selected
backend/Files/daemon all-target clippy with warnings denied, native quotas, paused
full-media eject, both controlled removal/cancellation cases, four helper delivery
tests and affected-crate formatting pass. Logs use the
`/tmp/portable-drive-ram-namespace-` prefix (`backend.log`, `clippy.log`,
`native-quota.log`, `native-regressions.log`, `builder-tests.log`). Both normal and
test-gated companions rebuild from the updated source patch; test controls remain
absent from the normal build.

The architecture comparison remains REGRESSION with no new crash-fixture finding
or additional clone group: 4301 versus 4289 groups, 7.13% duplication, average CCN
3.48, maximum 274 and reported cycles 144 versus 143. Selected measured fields are
retained in `.fitness/portable-drives-ram-namespace-architecture.json`. The shared
crash lifecycle and mutation completion avoid duplicated recovery/flush mechanisms.
The full architecture gate and item 3.7 remain open; interruption during an
unacknowledged request and concurrent pressure/admission still need evidence.

## Acknowledged writes across abrupt daemon death

The new guest test starts an owned test process containing the daemon service,
populates and pauses a RAM session, and publishes its session record to the parent.
The parent is the external writer: it holds the file open, receives successful
writes, then kills and reaps its daemon child without closing or fsyncing that
file. It waits for the validated backing image's exclusive lease to retire before
restarting against the same state. No guessed helper PID is signalled. The child
has parent-death handling, a bounded lifetime and an RAII kill/reap guard in its
parent. The internal probe is explicitly skipped in module-wide guest selection.

The negative run, `/tmp/portable-drive-vm-ram-crash-negative/report.json`, genuinely
loses the new file with the previous helper after successful recovery. The first
diagnostic run instead rejected recycled FUSE mount identifiers; the corrected test
checks an explicit successful recovery result and the retained image device/inode,
rather than assuming Linux cannot immediately recycle mount/minor numbers.

The companion patch now flushes filesystem metadata and cached blocks into the
tmpfs image before acknowledging stored write bytes. Flush errors clear the
successful-byte result and are translated back to the caller. This includes a
partial stored prefix on other error paths. The patched crash test covers a new
file, an overwritten existing file and an 8 MiB file written in 4 KiB chunks.
Each case checks exact recovered bytes, the same image identity/path, full-check
pending state and successful portable writeback before confirmed cleanup. The
8 MiB case took about 63 ms in the final bounded guest; this is one observed run,
not a general throughput guarantee. Data remains RAM-backed and cannot survive a
host reboot or power loss.

Final guest evidence is `/tmp/portable-drive-vm-ram-crash-accepted/report.json` and
its log: all three guest tests (crash matrix and both pressure tests) pass. The
backing-full case still returns ENOSPC with zero underlying free bytes and logical
headroom. The existing controlled partial-removal/cancellation and full-media/paused
eject fixtures both pass with rebuilt normal and gated helpers. Backend tests pass
91 cases with 34 explicit fixture entrypoints ignored; selected backend/Files/daemon
all-target clippy with warnings denied and four delivery tests pass. Logs:
`/tmp/portable-drive-ram-crash-backend.log`,
`/tmp/portable-drive-ram-crash-native-regressions.log`,
`/tmp/portable-drive-ram-crash-clippy.log`, and
`/tmp/portable-drive-ram-crash-builder-tests.log`.

The architecture comparison remains REGRESSION: 4301 versus 4289 clone groups,
7.14% duplication, average CCN 3.48, maximum 274 and reported cycles 144 versus 143.
The new crash fixture adds no reported hotspot or additional clone group; the
feature-wide gate remains open. Formatting is checked for the affected crate.
An initial workspace format invocation also formatted 141 previously unformatted
vendor files; each was restored only after its contents exactly matched rustfmt
applied to HEAD, with no vendor changes retained.

Item 3.7 remains Partial. Acknowledged data writes now have direct crash evidence;
namespace-only mutations (including empty creation, mkdir and unlink), death during
an unacknowledged request and concurrent pressure/admission still require work.

## Backing-tmpfs exhaustion and memory-pressure checkpoint

`vm_ram.sh` mounts two separate 512 MiB tmpfs stores inside the existing disposable
guest. The runner still exports code/tools read-only, exposes no host block devices
or network and retains failed command status. Shell and Rust both require the
guest marker and a distinct boot identity; Rust verifies the RAM-store filesystem
and capacity before allocating a fixture. The existing native filesystem tests
reuse that same boot-identity check. No host pressure or mount operation is used.

The memory case creates a dirty RAM copy, sets a deliberately tight configured
minimum around measured `MemAvailable` and allocates a 256 MiB pressure file.
Another RAM admission is refused while the original view remains readable and
writable. Releasing the file and explicitly restoring the fixture's normal minimum
allows another copy; discarding that copy preserves the original. This is not an
assertion that kernel `MemAvailable` immediately returns to its cold-start estimate.
Production defaults are unchanged.

The backing-store case observes a sparse 128 MiB image with 106496 allocated bytes,
fills the backing tmpfs to zero free bytes and verifies over 64 MiB logical image
headroom. The previous helper incorrectly acknowledged a 64 MiB write anyway.
The e2fsprogs 1.47.4 `unix_write_blk64` cache-eviction path stored `reuse_cache`'s
error in a local variable but returned its unchanged successful outer result.
The companion patch now propagates that error without clearing an earlier
write-through failure. Its source hash changes rebuild normal and gated helpers;
the complete corresponding patch remains in each generated source bundle.

The old-helper negative run fails on that falsely successful write:
`/tmp/portable-drive-vm-ram-pressure-io-negative/report.json`. The patched run passes
both pressure cases:
`/tmp/portable-drive-vm-ram-pressure-patched/report.json`. The final guest run is
recorded separately below. An external write to the exhausted view now reports
ENOSPC/EIO. Returning backing space and restarting the service retain the image's
device/inode and RAM path, recover the acknowledged edit and full-check marker,
and permit another edit plus successful media writeback. Failed external growth
is not advertised as a complete saved file or silently redirected to disk.

Final evidence is `/tmp/portable-drive-vm-ram-pressure-accepted/report.json` and its
guest log: both cases pass, with zero backing bytes free, 131747840 logical bytes
free and a reported `No space left on device (os error 28)`. Backend tests pass
91 cases with 32 explicit fixtures ignored. Six existing native quota, full-media,
controlled-removal, population, real FUSE unmount and restart fixtures pass with the
rebuilt normal/gated companions. Backend/Files/daemon all-target clippy with warnings
denied, four companion delivery tests, Python/shell syntax, repository formatting
and whitespace checks pass. Logs:
`/tmp/portable-drive-ram-pressure-backend-final.log`,
`/tmp/portable-drive-ram-pressure-native-regressions.log`, and
`/tmp/portable-drive-ram-pressure-clippy.log`.

The architecture comparison remains REGRESSION with twelve net new clone groups,
7.14% duplication, average CCN 3.48, maximum 274 and reported cycles 144 versus
baseline 143. Reusing the configured-service factory removes the initial new
constructor clone; the pressure fixtures add no reported hotspot. The feature-wide
gate stays open. Report:
`.fitness/portable-drives-ram-pressure-accepted-architecture.json`.

The shared fixture's configured-service constructor avoids another daemon setup
implementation. Existing resource/quota, full-media/eject and controlled-removal
fixtures remain relevant checks. Item 3.7 remains Partial: the directory-fsync kill
test is not evidence for an unflushed write held open by an external client. That
remaining case must kill an owned daemon child while the separate test parent
holds the acknowledged file open, wait for its helper's image lease to retire,
then verify recovery against that same image. Broader pressure/cancellation races
also remain open.

## Controlled mid-write removal checkpoint

The separate `--test-io-gate` helper builds from the same verified e2fsprogs
archive and normal patch, with one additional test-only patch. A private inherited
Unix socket arms a write and reports its stored position after at least 256 KiB.
The filesystem lock is released before the bounded 20-second control wait, so
metadata remains responsive while this data request is held. The control protocol
has its own mutex. The normal companion does not contain the gate; the gated Rust
constructor exists only under `cfg(test)`.

`removing_media_during_a_partial_write_retains_ram_and_queued_operation_results`
passes both normal failure and cancellation. Each case edits an 8 MiB RAM file,
verifies that the helper has stored a nonzero incomplete staged prefix, and queues
eject/unconfirmed discard while the write remains active. Cancellation cannot
release that owner early. An unrelated drive's rule operation completes while
those requests wait. The fixture lazily detaches only its owned FUSE mount, removes
its inventory entry, and returns a real EIO to the in-flight write.

The failed/cancelled copy retains its terminal result, original media file, complete
RAM edit, observed pending work and deliberately old drive-confirmation timestamp.
Queued eject reports failure after removal; unconfirmed discard preserves the RAM
view. More offline edits remain possible. Recovering the source filesystem finds
the original file and no unpublished staging residue. A portable edit made before
re-enrollment conflicts with the retained RAM edit: both complete variants appear
on both sides, and the additional offline file is copied back. Resuming automatic
catch-up clears observations generated by conflict installation without erasing
the earlier failed/cancelled operation result.

Build modes have separate fingerprints/source trees/output defaults. The builder
refuses test output at production packaging paths, including symlinked targets;
legacy normal caches remain accepted, and either mode change invalidates the
opposite cache. Source extraction/patching is staged and published only with the
matching completed-patch marker, so a failed patch cannot turn an incomplete source
directory into an accepted build. Four delivery tests cover both mode transitions,
path guards and interrupted-patch retry. Actual repackaging verifies source/license/
rebuild contents and compiled gate selection for both modes. The production executable
hash and mtime remain unchanged. Native startup now separates process launch from
mount-readiness/quota checks while retaining its existing limits and child owner.

Backend tests pass 91 cases with 30 explicit fixtures ignored. Five selected native
tests pass: gated removal (both cases), full-media/paused eject, incomplete initial
population/eject refusal, real owned FUSE unmount/cancellation, and offline daemon
restart/reconnect. Backend/Files/daemon all-target clippy with warnings denied,
Python compilation, delivery tests, repository formatting and whitespace checks
pass. Evidence:
`/tmp/portable-drive-ram-removal-backend-final.log`,
`/tmp/portable-drive-ram-removal-native-accepted.log`,
`/tmp/portable-drive-test-gate-unit-final.log`,
`/tmp/portable-drive-test-gate-packaging-final.log`, and
`/tmp/portable-drive-ram-removal-clippy.log`.

The architecture gate remains REGRESSION with unchanged material totals: twelve
net new clone groups, 7.14% duplication, average CCN 3.48, maximum 274 and reported
cycles 144 versus baseline 143. Launch/readiness and source-preparation/publication
boundaries remove the initial new Lizard CCN hotspots. The builder entrypoint still
has a structural finding from its necessary cache-mode/path validation and verified
archive admission. No new clone group is introduced. Report:
`.fitness/portable-drives-ram-removal-final-architecture.json`.

This is actual kernel FUSE mount removal plus controlled I/O failure, not a claim
of physical USB unplug coverage. Items 3.5/3.6 remain Partial for their remaining
filesystem/device and cancellation matrices. Underlying-tmpfs pressure and
unflushed crash recovery remain open under 3.7.

## RAM pre-unmount and full-media checkpoint

Pre-unmount planning now includes paused RAM mirrors while preserving ordinary
folder pairs' pause policy. Incomplete RAM population is refused rather than
silently omitted or marked ready by a partial preflush; resuming synchronization
or explicitly discarding the incomplete view are the two recovery choices. Export
can preserve its current contents before discard, but does not itself unblock
pre-unmount admission. Failed reconciliation explicitly reports retained RAM
contents and leaves pending acknowledgements/drive confirmation unchanged.

The new native `full_media_retains_ram_edits_and_paused_eject_waits_for_preflush`
fixture fills only an owned 128 MiB ext4/FUSE filesystem. A separate RAM view has
an 8 MiB edit; the source has insufficient allocation for its staged replacement.
Real ENOSPC leaves the original portable file and complete RAM edit intact, with
no unpublished temporary file left behind. A deliberately old confirmation date
makes the failed-write assertion independent of same-second timestamp coincidence.
An explicit eject while paused hits the same preflush failure and never calls the
unmount authority. Releasing the owned space reservation permits flush, clears
pending work and advances confirmation. Another edit while still paused is
installed before the test's held unmount authority runs.

While that authority is held, an unconfirmed discard remains pending and an
unrelated drive's policy request completes. After release, eject completes and
the discard is refused. The RAM view remains browsable/editable offline; another
unconfirmed discard still retains its bytes. Explicit confirmed discard removes
the view, enrollment and pending ledger. The existing real normal-FUSE-unmount
fixture continues proving busy-reader refusal and pin retirement separately; the
new full-media fixture uses an owned inventory authority and does not claim a real
block-device eject or FAT/exFAT/NTFS full-media coverage.

Four explicit native tests pass: the new full-media case, cancelled initial
population/eject refusal/resume, actual owned FUSE unmount/cancellation retention,
and offline daemon restart/reconnect. Backend tests pass 91 cases with 29 explicit
fixtures ignored; selected backend/Files/daemon all-target clippy with warnings
denied and repository formatting pass. Logs:
`/tmp/portable-drive-ram-eject-backend-final.log`,
`/tmp/portable-drive-ram-eject-native-final.log`,
`/tmp/portable-drive-ram-eject-media-accepted.log` and
`/tmp/portable-drive-ram-eject-clippy-final.log`.

The shared native-source factory replaces duplicate FUSE setup. Shared confirmed
discard assertions also verify enrollment/ledger cleanup. RAM session/result
persistence now belongs to the existing RAM pending owner and remains in the
generic pair-result transaction. Separating pre-unmount pair policy lowers
`partition_plan` CCN from 26 before this checkpoint to 22; generic `persist_result`
no longer exceeds the CCN hotspot threshold. The broader architecture gate remains
open: twelve net new clone groups, 7.14% duplication, average CCN 3.48, maximum 274
and reported cycles 144 versus baseline 143. The extra clone initially introduced
by repeated test cleanup was removed. Report:
`.fitness/portable-drives-ram-eject-accepted-architecture.json`.

Items 3.5 and 3.6 remain Partial. These tests do not establish mid-write physical
removal, unflushed process death, underlying-tmpfs pressure, or all accepted-write
and eject/discard interleavings.

## RAM pending-status checkpoint

Commit `200f1174` adds a bounded SQLite pending-path ledger, retained sync
checkpoints and a filesystem flush before drive confirmation. Distinct raw path
names, including removals and renames, retain at most 4096 entries/1 MiB per
session. Unknown coverage has its own full-check marker. Updating a queued name
assigns a new monotonic sequence; full and partial acknowledgements cannot consume
newer edits, and replay after an empty ledger cannot clear newly inserted work.
Restart preserves observed names and requires a complete comparison. Recovered
offline RAM mounts receive watches even while their source is absent. Persistence
errors make counts explicitly uncertain until a successful full-check admission.

Files shows observed counts and the last confirmed drive reconciliation, with
drive identity and RAM path in its menu/Jobs description. Saving elsewhere retains
its separate export history. Routine scans still schedule complete reconciliation
without repeatedly declaring coverage lost. Unavailable watches, registration/event
loss and inventory changes retain conservative full-check behavior. The UI run
exposed the earlier routine-scan warning problem; the native fixture now samples
multiple periodic scans after reconnect and verifies that clean coverage stays clear.

The real tmpfs/FUSE lifecycle test passes with offline edits, durable export,
offline shutdown/restart, another observed RAM edit after recovery, reconnect and
graceful shutdown with an open file. Export leaves both the media baseline and
drive-confirmation timestamp unchanged. Reconciliation clears only its covered
observations and confirms the drive after the filesystem flush. Raw-name, byte
budget, count budget, partial/full acknowledgement and stale-checkpoint replay
fixtures pass. Missing legacy fields imply neither a clean queue nor a confirmed
drive flush.

Private dark/light `--ram-pending-only` runs pass, with PNGs inspected. They
exercise actual Copy to RAM controls, online writeback, offline counts/disabled
flush, durable export retaining pending work, and clean reconnect. Reports:
`/tmp/portable-drive-ram-pending-accepted-dark/report.json` and
`/tmp/portable-drive-ram-pending-accepted-light/report.json`. Test OCR uses the
existing `/tmp/little-clip-tessdata` through `TESSDATA_PREFIX`; the first run without
it failed before exercising RAM controls. The harness closes context menus with an
outside click, matching egui's context-menu behavior.

Validation: backend 91 passed/28 explicit fixtures ignored, plus the selected native
lifecycle fixture; Files 982 passed/six ignored; core 452 passed/three ignored;
CLI eight, daemon 35, selected package integrations and twelve core doctests pass.
Final targeted Files status/control tests, selected-package all-target clippy with
warnings denied, application/helper builds, rendered core API documentation,
Python compilation, repository formatting and whitespace checks pass. Logs:
`/tmp/portable-drive-ram-pending-{packages,backend-scheduling,native-scheduling-final,ui-logic-accepted,clippy-final,docs,format-final}.log`.

The feature-wide architecture gate remains REGRESSION against the original
baseline: duplication 7.30% to 7.15%, average CCN 3.44 to 3.48, maximum 274,
twelve net new clone groups and reported cycles 143 to 144. The RAM checkpoint
adds no net clone group or reported hotspot after separating one-path budget
admission from batch persistence and keeping tracking-error handling in its owner.
The reported extra self-cycle remains the previously documented admission-fixture
name collision. Broader architecture findings remain open. Raw report:
`.fitness/portable-drives-ram-pending-accepted-architecture.json`.

This completes item 3.4; it does not establish interrupted media-write safety,
dirty-discard/eject waiting or memory-pressure behavior under items 3.5–3.7.

## Catalog exclusion boundary checkpoint

The real FUSE test now verifies the fixed-size coverage attribute, an excluded
folder versus a captured empty folder, normal and pinned navigation errors,
unchanged file revisions, and zero file payload opens during directory inventory
(including a TypeScript filename). Ordinary filesystems with an identically named
attribute do not become catalog views, and existing inventory serialization and
revision semantics remain compatible. Core owns the one shared bounded lossless
mount inventory parser; the backend reuses it.

Dark and light private desktop runs passed `--catalog-boundary-only`. Their PNGs
were inspected: the full label fits the Size column, empty folders remain distinct,
and the navigation error wraps even with a long mount path. Reports are under
`/tmp/portable-drive-catalog-boundary-final-{dark,light}/`. The metadata observation
is display-only and does not authorize content access or indexing.

Validation: backend 69 passed/25 explicit fixtures ignored; core 450 passed/three
ignored; Files 977 passed/six ignored; all selected-package integration tests and
twelve core doctests passed. The current native FUSE fixture and five Files UI
logic tests passed separately. Selected-package all-target clippy, builds, API-doc
generation/inspection and package formatting passed. Workspace-wide formatting
reports 141 unchanged vendored files, with no failures outside `vendor/`; those
files were not reformatted as part of this feature.

The original architecture gate remains REGRESSION: duplication 7.30% to 7.17%,
average CCN 3.44 to 3.48, maximum 274 unchanged, twelve net new clone groups,
and reported cycles 143 to 144. The extra reported self-cycle is the admission
fixture's `cleanup` calling `self.temp.cleanup()`, not recursive invocation of its
own method. Reusing `pin_content_directory` removed the new detector hotspot;
the broader clone/complexity review stays open. Raw report:
`.fitness/portable-drives-catalog-boundary-reviewed-architecture.json`.

At this boundary checkpoint, saved-record redaction was still unfinished. The
following redaction checkpoint implements that work.

## Saved catalog redaction checkpoint

Excluding a subtree now transactionally queues saved metadata cleanup. Mounted
catalog helpers retain shared file leases; cleanup takes an exclusive lease and
also checks legacy catalog mounts before changing a database. Busy readers retain
their original snapshot. The existing bounded bulk worker applies cleanup after
unmount, preserves original capture/source times and coverage, records a separate
redaction date/revision, compacts the database and retires the durable intent.
Restart replays incomplete work idempotently, even with the source absent. Older
rules are migrated once and repeated pending requests coalesce. Historical catalog
enumeration is paginated without a first-thousand limit. Source files, backup
payloads/manifests and enrolled sync baselines are retained.

Files discloses capture/redaction dates, pending reader release and retry failures.
Its catalog context-menu identity survives transient status-row changes; a real
egui regression test fails without the persistent menu key and passes with it.
Private dark/light `--catalog-redaction-only` runs both passed, including a held
FUSE file, busy-unmount refusal, cleanup after release and remounted Not catalogued
coverage. Reports: `/tmp/portable-drive-catalog-redaction-accepted-dark/report.json`
and `/tmp/portable-drive-catalog-redaction-accepted-light/report.json`.

Final serial affected-package tests passed: backend 78 (26 ignored), Files 979
(six ignored), core 451 (three ignored), CLI six, daemon 35, selected integrations
and twelve core doctests. Log:
`/tmp/portable-drive-catalog-redaction-tests-serial.log`. One earlier concurrent
system-observation test saw source identity invalidation; isolated and full serial
runs subsequently passed. Selected-package build and all-target clippy with
warnings denied, core/backend documentation, Python compilation and repository
`cargo fmt --check` passed. The earlier `cargo fmt --all --check` result included
141 unchanged vendored dependency files; bare repository formatting passes.
Explicit native FUSE/legacy-helper tests pass. Compaction of 4096 actual file
records reduced the catalog from 1,810,432 to 61,440 bytes and retained all source
files (`/tmp/portable-drive-catalog-redaction-compaction-final.log`).

The original-baseline architecture result remains REGRESSION: duplication 7.30%
to 7.16%, average CCN 3.44 to 3.48, maximum 274 unchanged, twelve net additional
clone groups and reported cycles 143 to 144. No new UI test clone was reported;
the extra cycle is the previously documented cleanup-name false match. Reused
transactional entity visiting removed duplicate pagination. The broader gate
remains open. Raw report:
`.fitness/portable-drives-catalog-redaction-ui-architecture.json`.

## Catalog provider validation checkpoint

Catalog provider validation checkpoint: provider revision and SHA-256 validation
now operate on the retained content descriptor, using core FileSource checks
before returning it. File-tree backups require their saved StorageIdentity;
missing legacy identities and replaced directories cannot authorize new contents.
Tests cover a replaced name whose new file has the expected digest while the
retained file has different bytes, matching hashes with changed timestamps,
same-size/mtime tampering, and fallback from a stale newer backup.

Backend tests pass 82 cases (27 explicit fixtures ignored), and the separately
selected native FUSE provider-change test passes against the newly built actual
helper. It reads part of a file, modifies that provider while retaining mtime,
publishes a newer backup, verifies a new open's correct bytes and verifies ESTALE
on the original open handle. Logs:
`/tmp/portable-drive-provider-validation-backend-reviewed.log` and
`/tmp/portable-drive-provider-validation-fuse-reviewed.log`. Backend all-target
clippy with warnings denied and repository formatting pass. The native test uses
a separate helper process: the initial in-process test design deadlocked while
forking with its own FUSE client handle. Both failed disposable mounts/processes
were retired and their owned fixture directories removed.

The original architecture result remains REGRESSION, with the same 4301 clone
groups, 7.16% duplication, average CCN 3.48, maximum 274 and 144 reported cycles.
Sharing timestamp-preserving mutation setup removed both newly reported fixture
clones; provider resolution CCN fell from 29 to 25. No broader gate is closed by
these tests. Report:
`.fitness/portable-drives-provider-validation-reviewed-architecture.json`.

## Partition-layout checkpoint

Drive observations now retain optional typed partition layout, and the existing
manifest source record persists it without changing the SQLite schema or backup
payload format. Facts include the partition number, fixed-512-sector start and
checked byte offset, reported logical sector size, type/label/flags and immediate
containing table type/identifier. Missing values and overflow stay unknown;
whole-volume/crypt/optical observations do not inherit a guessed layout. Older
records deserialize with no layout. Enrollment evidence remains unchanged.

Bounded inventory compatibility is separated from mount reconciliation. Injected
query responses cover missing optional columns, missing DISK-SEQ and both missing,
with at most three attempts and no invented lifetime. Parser tests cover 4 KiB
logical sectors, zero offsets, conversion overflow, immediate nested-table ownership
and legacy JSON. The optional layout is boxed to keep the frequently passed Drive
record compact rather than inflating the retained partition completion enum.

`/tmp/portable-drive-vm-partition-layout-final/report.json` passes with three
successful filesystem markers. Real guest FAT32/exFAT/NTFS tests each assert GPT
partition number one, 2048 fixed sectors / 1 MiB offset, logical sector size,
table UUID/type and partition type; the checksummed completed image manifest
retains the exact observed layout. Existing authorized/denied access, busy-source,
source/image hashes, read-only providers and restoration checks also pass.

Final affected-package tests pass 84 backend cases (27 explicit fixtures ignored),
979 Files (six ignored), 451 core (three ignored), six CLI, 35 daemon, selected
integrations and twelve core doctests. Log:
`/tmp/portable-drive-partition-layout-packages-final.log`. All-target clippy with
warnings denied passes across those five packages. The normal helper build,
core/backend documentation and repository formatting pass. Rendered PartitionLayout
documentation was inspected for all nine fields and the partition-only contract.

The original architecture result remains REGRESSION: 4301 clone groups, 7.16%
duplication, average CCN 3.48, maximum 274 and 144 reported cycles. This change
adds no clone group; separating the command compatibility stage removes the
reported discovery complexity hotspot. Raw report:
`.fitness/portable-drives-partition-layout-final-architecture.json`.

## Complete exclusion-rule traversal checkpoint

Catalog capture and index-policy publication now use the existing transactional
keyset visitor for every saved rule. RAM-session/allocation exclusions also use
that visitor, and managed backup paths are collected within the same retained
snapshot. The old thousand-record cutoffs are removed. Publication sorts and
deduplicates paths, and compares an existing registry against the bounded new
snapshot length so an unchanged oversized policy is not rewritten repeatedly.
Index clients still reject oversized/malformed/unreadable registries entirely.

Both new regression tests failed before the fix: catalog capture entered an old
excluded subtree (three records instead of two), and a separate core policy client
missed the oldest non-UTF-8 exclusion. They now pass, including whole-drive catalog
refusal, all 1026 policy entries, child-path admission, unrelated allowed paths,
malformed/oversized fail-closed behavior and restored-policy recovery. The client
probe runs after service shutdown to prevent periodic publication from racing its
intentional registry faults. Logs:
`/tmp/portable-drive-policy-pages-before.log`,
`/tmp/portable-drive-policy-pages-after.log`, and
`/tmp/portable-drive-policy-pages-client-final.log`.

All 86 backend tests pass (28 explicit fixtures ignored), with backend all-target
clippy/warnings denied and repository formatting passing. The architecture result
remains REGRESSION, with no additional clone group (4301), 7.15% duplication,
average CCN 3.48, maximum 274 and 144 reported cycles. The capture/publication
functions retain necessary explicit snapshot and whole-root refusal branches;
there is no second pagination mechanism. Report:
`.fitness/portable-drives-policy-pages-architecture.json`.

At this checkpoint the editor still needed a direct lookup. The following
checkpoint closes that gap without removing status pagination.

## Exact policy-editor lookup checkpoint

GetRule is a read-only request with a lossless relative path. It uses the existing
stable rule key and a read-only SQLite connection, rejects mismatched stored
addresses and creates no operation. The wire envelope stays a direct Drives read.
Files reuses its bounded request queue and dialog generations to wait for the
exact reply; cancelled/stale replies are ignored, and failures or wrong-address
replies cannot open a default editor. Whole-drive settings now load saved flags
instead of unconditionally starting enabled. Default flags are displayed only
after a confirmed absent override; inherited exclusions still apply.

The CLI exposes `get-policy` and fixes omitted whole-partition subtrees in both
read/write policy and pairing commands. Policy writes require both booleans,
avoiding implicit resets when a flag is omitted. Rule execution publishes the
current index-policy file before reporting successful completion rather than
waiting for the five-second discovery cycle.

Backend tests cover exact root/raw-byte rules older than the status page, missing
rules, invalid paths, corrupt key/address pairs and zero operations from reads.
Core IPC tests roundtrip the raw path and typed reply while verifying direct-read
classification. Files tests cover deferred editing, stale/cancelled replies,
lookup failures and mismatched/unexpected responses. CLI tests cover root/folder
reads, omitted root subtrees and rejection of incomplete policy writes.

Dark and light private desktop runs pass `--policy-editor-only`. They seed two
independent flag combinations before 105 newer rules, verify both are absent
from the first status page, reopen the actual root/folder editors, save without
changing a checkbox, wait for completed UI mutations and query the resulting
stored flags. Both original combinations are retained. Screenshots were inspected
for checkbox state and complete layout. Reports:
`/tmp/portable-drive-policy-editor-dark-final/report.json` and
`/tmp/portable-drive-policy-editor-light-final/report.json`.

Affected-package tests pass 88 backend cases (28 explicit fixtures ignored), 981
Files (six ignored), 452 core (three ignored), eight CLI and 35 daemon tests, plus
selected integrations and twelve core doctests. Full package log:
`/tmp/portable-drive-rule-lookup-packages-final.log`; final backend fixture review
and CLI checks also pass in the corresponding `backend-final`/`cli-final` logs.
Selected-package all-target clippy/warnings denied, normal binaries, the owned
fixture helper, core/backend API docs and repository formatting pass. Rendered
GetRule/Rule documentation was inspected. The initial wrapped-menu OCR failure
was corrected by targeting its visible second line; product rendering was intact.

The original architecture gate remains REGRESSION, with no additional clone group
(4301), duplication 7.15%, average CCN 3.48, maximum 274 and 144 reported cycles.
Tests reuse the existing TestDrives owner and share the published-policy reader
with backup tests; both new fixture clones were removed. The product reuses the
existing IPC/SQLite/request-generation mechanisms. Raw report:
`.fitness/portable-drives-rule-lookup-verified-architecture.json`.

## Cross-cutting gates

- Preserve a headless core/backend and independent file-manager lifecycle; no workbench application dependency.
- Preserve directory/source identities, lossless paths, accepted write ownership and completed mutations through failures/cancellation.
- Verify every section's delivery gate against the corresponding item matrix, including real filesystem/authorization flows.
- Keep implementation commits reviewable and leave personal configuration edits uncommitted.
- Run the final workspace/format/clippy/architecture checks only after the remaining implementation changes, and retain measured filesystem/UI evidence.

The goal remains active while any row or cross-cutting gate lacks direct completion evidence.

RAM-export follow-up: Save RAM now uses the retained reconciliation pool and held source/output roots. Cancellation retains completed output; a retry into a new destination preserves directory modes/times. Export status and the last successful export are separate persisted fields from media writeback, with backward-compatible record defaults. The native removal/reconnect/restart fixture proves that an offline export leaves the media baseline unchanged and reports its saved location. Backend tests: 36 passed, nine explicit fixtures ignored; the selected native lifecycle fixture, two core drive-schema tests and file-manager compilation passed. Pending writeback counts, large-export responsiveness acceptance and the other remaining audit gates still need direct evidence. Architecture comparison is unchanged in its material result: REGRESSION, seventeen net new clone groups, 7.23% duplication and average CCN 3.48. Report: `.fitness/portable-drives-ram-export-architecture.json`.

## RAM follow-up verification

The standalone filesystem companion is packaged in commit `9c41da5c` with source,
license, pinned upstream checksum and local atomic-NOREPLACE patch. Ordinary backend
checks passed 30 tests with seven explicit host fixtures ignored. Explicit native runs
passed RAM byte/inode exhaustion, aggregate reservation refusal, live-helper ownership,
open-file graceful restart, forced-exit directory-fsync durability, daemon removal/reconnect/restart and concurrent-backup
writeback tests. Sparse logical growth is rejected before reading its payload. A cancellation test first reproduced stale enrollment metadata overwriting a live mount record, then passed after preserving the updated backing identity.

The architecture comparison against the original baseline still reports REGRESSION:
7.30% to 7.24% duplication, average CCN 3.44 to 3.47, max 274 unchanged, dependency
cycles 143 unchanged, thirteen net new clone groups. Shared comparison limits and
owned-mount recognition remove repeated policy. Remaining backup/publication and
process-adapter duplication/complexity stays an open review item; the result is not
represented as a passing gate. Raw report: `.fitness/portable-drives-ram-architecture.json`.


Shutdown follow-up: native test-support IPC verifies that SIGTERM exits successfully
and a still-open, un-fsynced RAM file survives restart while its sync pair stays
paused (the original source never receives the file). Launcher mocks verify that a
busy stop retains its PID/socket and never sends SIGKILL. `systemd-analyze --user
verify little-screen-clip.service` and shell syntax checks pass. The actual running
user daemon and installed systemd configuration have not been changed.

Latest shutdown architecture checkpoint: duplication 7.30% → 7.23%, average CCN
3.44 → 3.47, max 274 unchanged, cycles 143 unchanged. Fourteen net new clone groups
still make the original-baseline comparison a REGRESSION; adapter duplication and
new hotspots remain unfinished review work. Report:
`.fitness/portable-drives-shutdown-architecture.json`.

RAM pressure follow-up also needs a worst-case single-directory listing test:
upstream fuse2fs uses high-level readdir buffering. The native process is capped at
512 MiB, but successful paging/controlled failure for very large, long-name RAM
directories is not yet proven. The million-file catalog fixture does not prove
that separate RAM-server case.


Scheduling checkpoint: 35 ordinary backend tests pass with nine explicit native/scale
fixtures ignored. Six selected native RAM fixtures pass, including a 1 GB population
beside prompt independent RAM writeback, cancelled-copy resume and real normal-unmount
pin retirement. Full scans and RAM population retain task ownership to actual exit;
shutdown drains queued and running reconciliations. Pending automatic passes keep
arrival order and share bounded event batches. A caught worker panic preserves the
already-written fixture and leaves the pool able to execute its next job.

Watch registration reuses the scan's descriptor-backed frame, advances in 4096-entry /
five-millisecond slices, and discloses incomplete coverage through a forced full scan.
Event reads also yield after bounded bytes/time. This does not establish a hard deadline
for an individual filesystem metadata syscall. Remaining owner-thread setup is still
unfinished, as are the other listed plan and host gates. Save RAM subsequently moved
to the retained pool (see the export follow-up).


The scheduler architecture checkpoint remains REGRESSION against the initial baseline:
7.30% → 7.23% duplication, average CCN +0.04, max 274 unchanged, cycles unchanged,
seventeen net new clone groups. Shared two-drive fixtures and bounded operation/content
waiters removed six accidental clone groups from the first scheduler measurement.
The remaining domain guards/adapters and hotspots still need the final architecture
review. Report: `.fitness/portable-drives-scheduler-final-architecture.json`.
A queued-cancellation fixture additionally verifies that a cancelled Save RAM request
never creates its destination during admission.

Preference-persistence checkpoint: the backup picker writes only its selected path
through core's comment-preserving TOML editor and guarded atomic file installation.
The daemon captures its configuration path at startup; owned fixtures inject a
private path or disable preference-file writes. Selection/restart, failed writes,
explicit reload-to-unset and stale-SQLite refusal pass the service fixture. Core
tests cover retained comments, modes, hard links, symlinks, raw path bytes,
concurrent edits and parent replacement. Validation: 447 core tests passed (three
host fixtures ignored), all fourteen configuration tests passed again after the
final read-admission simplification, 37 backend tests passed (nine explicit fixtures
ignored), and core/backend all-target clippy passed with warnings denied.

Architecture still reports REGRESSION: seventeen net new clone groups, duplication
7.30% to 7.23%, average CCN 3.48, max 274 and cycles 143 unchanged. The new guarded
configuration save is also reported at CCN 20 and remains a review hotspot;
the architecture gate has not passed. Report:
`.fitness/portable-drives-settings-architecture.json`.


RAM-preparation checkpoint: source inventory, reservation, formatter and initial
mount now run on one retained worker. Quota reloads and further RAM admissions
wait until it exits. A held-preflight native fixture proves that another real RAM
session still flushes an edit and accepts Pause; cancellation keeps the first
operation unfinished until its worker is released, then removes its unpublished
setup before applying a deferred quota reduction. Native removal/reconnect,
large-population, cancelled-population, quota and unmount-pin fixtures still pass.

Preparation journals its metadata scan before enumeration and its private image
before formatting. Session/pair publication removes that journal transactionally;
initial and recovered views share guarded mounting and atomic ready-state updates.
Fault-state fixtures prove that restart retires only the abandoned scan/empty
image, refuses replaced allocation directories, and preserves published edits.
Cancellation cleanup stays on the worker. Startup allocation cleanup and retained
RAM filesystem recovery still run during coordinator startup and need the separate
startup responsiveness acceptance matrix.

Validation: 38 ordinary backend tests passed with eleven explicit fixtures ignored;
eight selected native RAM fixtures passed in 9.70 seconds. Both setup recovery
fixtures and the updated quota-reduction/preflight fixture passed again after test
fixture consolidation. The rebuilt test-support IPC host passed all three shutdown
tests, including SIGTERM durability of an unclosed RAM file created through a
worker-owned native server. The actual user daemon remains untouched.

Architecture remains REGRESSION against the original baseline: seventeen net new
clone groups, duplication 7.30% to 7.22%, average CCN 3.48, max 274 and cycles 143
unchanged. Sharing source validation and mount publication removed repeated policy;
consolidating restart fixtures removed the new test clone. Admission and shared
mount guards still have CCN 17 and remain review hotspots. Report:
`.fitness/portable-drives-ram-preparation-architecture.json`.

Unmount-scope checkpoint: mount coordinates are observed once with each pinned root
and reused only as scheduling evidence. The scope itself owns no file descriptor;
a real FUSE fixture proves it does not keep a retired mount busy. Unknown same-device
coordinates conservatively overlap. Four root-policy tests, ordinary backend tests
and backend all-target clippy pass. The original architecture comparison remains
REGRESSION with seventeen net new clone groups and average CCN 3.48; this checkpoint
adds no clone group. Report: `.fitness/portable-drives-unmount-scope-architecture.json`.


Partition-preparation checkpoint: Eject and partition-image requests share retained
preflush/unmount stages on one bounded worker. Pair/RAM status updates are committed
together before advancing past each flush. All worker admission now shares the same
captured scope-overlap policy. Snapshot reuse avoids rediscovering the drive twice
per enrolled folder during a single pre-unmount admission. Image requests reserve
the future bulk slot and keep their admitted destination/configuration through the
handoff; in-flight destination exclusions survive preference changes.

Authority refusal and cancellation fixtures prove that no completed image is
advertised and no partition backup folder is created. A real owned FUSE fixture
first refuses normal unmount with an external pin; after releasing it, another RAM
session flushes an edit while unmount is held. Cancellation waits for that result
and records the completed eject, and remounting the owned fixture verifies the last
local edit was flushed. Actual UDisks/PolicyKit acceptance remains host-gated.

File backups also use the common managed-destination guard. A restarted native
fixture with a backup directory pointing into private RAM backing refuses the
operation before creating any backup entry or damaging the image.

Validation: 40 ordinary backend tests passed; nine native RAM fixtures passed in
11.89 seconds, and the added private-backing refusal fixture passed separately.
The rebuilt test-support host passed all three shutdown tests. Targeted backend
clippy passes with warnings denied; daemon, file-manager and CLI compilation also
passed. No user daemon or attached media were changed.

Remaining partition work includes precise size/free-space presentation, device-node
lifetime binding before/after authorized open, explicit remount restoration and
phase-specific durable restart recovery. These remain required rather than being
inferred from the narrower unmount tests. Architecture comparison still reports
REGRESSION; admission guards and the original clone/complexity backlog remain under
review. The final report for this checkpoint is recorded below.

Final partition checkpoint comparison remains REGRESSION: seventeen net new clone
groups, duplication 7.30% to 7.22%, average CCN 3.48, max 274 and cycles 143
unchanged. Consolidating admission policy, accepted-request fixtures and shared
barriers removed four new clone groups found in the first measurement. The partition
admission function remains a CCN-20 review hotspot. Report:
`.fitness/portable-drives-partition-preparation-architecture.json`.

Selected-root safety follow-up: enrollment and every later synchronization resolve
selected subtrees through the retained partition directory walk. A replacement
symlink cannot redirect a selected subtree outside that partition. Retained roots
also check their descriptor's current resolved name; a moved root makes its scheduling
coordinates uncertain until the task retires. Runtime root checks reuse enrollment's
managed-storage guard, with only the verified RAM session's own local view exempted.
Missing RAM-session metadata cannot authorize synchronization.

Owned fixtures prove that rejected linked enrollment creates no output folder,
later subtree replacement leaves unrelated host files untouched, relocation into
the source cannot recursively mirror itself, and relocation into managed backups
cannot write there. Validation: 43 ordinary backend tests passed (thirteen explicit
fixtures ignored), all ten selected native RAM/unmount fixtures passed in 12.68
seconds, and backend all-target clippy passed with warnings denied. Shared test
enrollment/completion helpers removed the two new fixture clones initially found.
The overall architecture result remains REGRESSION: seventeen net new clone groups,
7.22% duplication, average CCN 3.48; the common managed-storage guard is a CCN-16
review hotspot. Report: `.fitness/portable-drives-sync-root-architecture.json`.

Remaining identity coverage includes real bind/case-fold aliases, live mounted-source
binding to the selected block device, device-node lifetime checks through authorized
image open, and the full concurrent relocation/reader matrix. These are still open.

Device-lifetime checkpoint: image jobs now retain an O_PATH metadata pin from
admission through preflush, unmount, authorization, both image passes and publication.
The guard reuses core's full metadata fingerprint and namespace/mount observations.
The authorized descriptor must be a matching block device and return the originally
observed kernel disk sequence. Discovery keeps this transient sequence separate from
persistent enrollment evidence; old records deserialize with an unknown sequence.
An older lsblk can still supply ordinary inventory, but cannot admit an unverified
image backup.

Owned fixtures reject a device pathname replaced while unmount is pending, reject
ordinary-file authorization descriptors and unknown sequences, and inject a lifetime
failure at image verification without replacing the previous completed image. These
fixtures do not substitute for real PolicyKit/block-device acceptance. Live mounted
source binding and the full real-media identity matrix remain open.

Validation: 45 ordinary backend tests pass (thirteen explicit fixtures ignored).
All ten selected native RAM/unmount fixtures also pass (12.25 seconds). Backend
all-target clippy passes with warnings denied, and the daemon, file manager and CLI
compile. Sharing the two-pass
read loop and held-unmount fixture removed the additional clone groups discovered
during this checkpoint. Architecture still reports REGRESSION against the original
baseline: seventeen net new clone groups, duplication 7.30% to 7.21%, average CCN
3.48, max 274 and dependency cycles 143 unchanged. Report:
`.fitness/portable-drives-device-lifetime-architecture.json`.

Bulk-root checkpoint: file backup and catalog collection receive their admitted
source roots instead of reopening mount pathnames inside the helper. File and
image backups similarly receive the admitted destination root; UUID folders are
resolved through its retained directory walk. Btrfs commands and image staging use
the selected backup parent's retained handle. Catalog collection receives its
admitted state root and creates the catalog database through that handle.

Owned source/destination/state replacement fixtures refuse collection without
touching replacement canaries or publishing a new completed artifact. These are
admitted-root checks; they do not prove the remaining mounted-block binding,
concurrent bind-alias or all operational SQLite state-path replacement cases.
File/catalog fixtures now retain their roots across invocations, sharing admission
and version setup rather than repeating pathname opens at every call.

Validation: 47 ordinary backend tests pass (thirteen explicit fixtures ignored).
The real Btrfs file/image test passes with each 4 KiB edit allocating 256 KiB
exclusively in an 8 MiB version and preserving the original bytes. The real FUSE
catalog fixture passes offline metadata, unavailable-content errors, backup reads,
excluded directories, write rejection and provider recursion refusal. The native
concurrent-backup fixture also passes independent RAM writeback and cancellation.
Daemon, file-manager and CLI compilation passes. Backend
all-target clippy passes with warnings denied. Architecture remains REGRESSION,
with twelve net new clone groups (down from seventeen at the previous checkpoint),
7.21% duplication and average CCN 3.48; max CCN 274 and cycles 143 are unchanged.
Report: `.fitness/portable-drives-bulk-roots-architecture.json`.

Partition-checkpoint follow-up: existing operation records now retain the selected
drive/destination, typed flush/unmount/image phase, whether this operation confirmed
the unmount, and a completed image's identifier. Image progress distinguishes copying
from byte-for-byte verification. Critical phase recording failures stop further
image admission/publication; a journal failure after actual publication is reported
without discarding the already-completed image result. Unmount completion is delivered
to its owner before recording the next checkpoint, preserving the known effect if
checkpointing fails.

Restart retains those facts and reports an interrupted authorization request as an
uncertain effect instead of declaring it failed. No mount action is replayed from
the journal. Eight owned interruption states and legacy records pass restart checks;
owned image tests verify phase order, verification-time source failure and checkpoint
failure before publication while retaining the previous current image. The details
window shows the selected partition size and destination from the persisted context.
The explicit restoration option and pre-admission space/size presentation remain
unfinished at this checkpoint.

Validation: 48 ordinary backend tests pass, backend all-target clippy passes with
warnings denied, and daemon/file-manager/CLI compilation passes. The real native
FUSE unmount/cancellation fixture and real Btrfs file/image delta fixture also pass.
The original-baseline architecture comparison still reports REGRESSION with twelve
net new clone groups, 7.21% duplication, average CCN 3.48, max CCN 274 and cycles 143.
Separating the existing operation-row renderer keeps the new partition context from
introducing a details-list complexity hotspot. Report:
`.fitness/portable-drives-partition-checkpoints-architecture.json`.

Mounted-state restoration follow-up: image requests expose an opt-in setting in the
drive menu and `--image --restore-mounted` in the CLI. Legacy requests default to
false; file backups reject the flag. Cleanup runs on retained workers after a
confirmed job-owned unmount, even after cancellation or an imaging failure. It
revalidates the original device lifetime and observed partition before and after
mount authority, preserves original read-only access, and does not mount an
originally unmounted or already restored partition. Scheduling claims survive the
image/cleanup handoff while independent drives continue reconciling.

Typed restoration checkpoints retain separate errors. A completed backup with a
remount failure remains published and ends with `complete_with_warning`. Owned
fixtures cover held mount authority, cancellation after actual unmount, changed
device/node refusal, declined image open, readonly restoration, legacy requests,
and a real owned image publication whose later remount fails. The extended native
FUSE fixture performs a real unmount/remount around an injected image-open refusal;
this does not prove successful authorized raw-device imaging. Pre-admission space
estimates and reviewed selection/destination binding remain unfinished.

Validation: 54 ordinary backend tests pass, with thirteen explicit fixtures ignored;
all ten selected RAM/native fixtures pass separately. All three private shutdown
transport tests also pass after rebuilding the owned fixture. Backend all-target
clippy with warnings denied and daemon/file-manager/CLI compilation passed. Architecture still
reports REGRESSION against the original baseline: eleven net new clone groups,
7.20% duplication, average CCN 3.48, max CCN 274 and cycles 143. Shared completion,
authority and fixture paths remove duplicate logic; the image menu stays below the
complexity hotspot threshold. Report:
`.fitness/portable-drives-image-restoration-architecture.json`.

Backup-review follow-up: the destination prompt now requests a read-only daemon
preview instead of queuing independent preference and backup mutations. A single-use,
five-minute token retains the selected drive observation and source/destination
handles. Execution revalidates those facts, uses the captured destination even after
preferences change, and drops source review pins before unmount. Sixteen pending
reviews bound retained resources; cancellation, expiry, overlapping unmount and
shutdown retire them. GUI generations prevent late results/errors from replacing a
newer selection, and cancelled review cleanup does not emit a status notice.

The review shows exact partition capacity, destination and free bytes. Independent
images require their full size plus 64 MiB working headroom before unmount; Btrfs
permits shared/sparse allocation with an explicit full-image estimate and warning.
File admission checks working headroom without promising a precise allocation
estimate. Destination effective-user permissions and read-only state are checked,
and execution repeats space checks. A requested preference save must succeed before
copy/unmount admission. Full source traversal estimates, destination quota/capability
faults and final authorized-device acceptance remain under their original gates.

One-shot backup roots are durably registered before collection and policy publication.
They retain no-index and sync-recursion protection after success, publication failure,
preference changes and restart. Older completed versions supply historical roots too.
Real bind/relocation aliases and every recursive consumer still need their full audit.
Private UI captures showed ordinary folder previews rendering backup descendant
metadata. The no-index consumer follow-up below addresses that entry point;
the broader alias and consumer inventory remain unfinished.

UI verification also exposed two independent defects: mount row IDs followed list
positions, and long notification labels pushed Dismiss outside the window. Commits
`cc37ec81` and `e42a1e7e` fix these with regression tests that failed beforehand and
pass afterward. The driver now observes job completion/notice dismissal before
measuring the next menu position and verifies small bordered captions separately.

Focused dark/light backup-review acceptance passed with nineteen observations each:
`/tmp/portable-drive-review-focus-dark-verified/report.json` and
`/tmp/portable-drive-review-focus-light-verified/report.json`. These runs cover lazy
selection, cancellation without preferences, file publication, and image-review
cancellation; they do not claim raw-device authorization or the full lifecycle matrix.

Validation for the reviewed-backup checkpoint: 63 ordinary backend tests pass with
fourteen explicit fixtures ignored; all ten selected RAM/native fixtures pass, as
does the new real Btrfs shared-allocation review fixture. File-manager tests pass
965 ordinary cases with six intentionally ignored; two core drive-schema tests and
three private shutdown/transport tests pass. Affected daemon/file-manager/CLI
all-target compilation and clippy with warnings denied pass, and CLI review/start
help exposes the new options. Rustfmt and diff whitespace checks pass for changed
sources. These are affected-component checks, not a new final-workspace claim.

The expanded full private UI scenario passes in both appearances with 47 observations
and no cleanup error: `/tmp/portable-drive-full-review-dark-verified/report.json`
and `/tmp/portable-drive-full-review-light-verified/report.json`. It covers the prior
RAM/sync/catalog/reconnect flow plus review cancellation, file publication and image
review, with bounded-caption OCR checks for menu and dismissal controls.

Architecture still reports REGRESSION against the original baseline: eleven net new
clone groups, 7.19% duplication, average CCN 3.48, max CCN 274 and cycles 143. This
checkpoint removes its initial extra clone groups by sharing backup admission,
settings persistence and owned review fixtures, and separates preview capture from
registration. The new preflight functions stay below the CCN hotspot threshold;
original feature-wide clone/complexity findings remain for final review. Report:
`.fitness/portable-drives-backup-review-architecture.json`.


No-index consumer follow-up: Shelf file-reference summaries now stop before enumerating
an excluded directory or reading its payload. Explicit browser navigation and guarded
individual-file reads remain available. Recursive photo discovery checks each directory
and entry before admission and does not follow child symlinks. Photo feature indexing
checks cached hits, decoder admission and completed features, so a rule introduced
during model initialization prevents fallback decoding and persistence. Audio discovery
checks before opening each directory; analysis, cached database loads and final snapshot
publication also apply the shared drive policy. A completed rescan removes excluded
sample observations from its replaced snapshot.

Four isolated policy fixtures pass without mutating the parent test environment or
using the live registry. They prove excluded/missing paths are rejected before opening,
policy changes invalidate cached observations, a valid photo is decodable when admitted
but produces no feature after exclusion during initialization, directory/file symlinks
cannot bypass recursive photo discovery, and direct navigation/reads remain possible.
The full file-manager library suite passes 969 cases (six ignored); the final scanner
suite passes five cases after adding symlink refusal, and the four policy fixtures
pass again with the valid-image positive control. Logs are
`/tmp/portable-drive-noindex-files-tests.log`,
`/tmp/portable-drive-noindex-scanner-final.log` and
`/tmp/portable-drive-noindex-tests-final.log`.

This does not yet prove every recursive consumer or every alias, nor immediate
retirement of already displayed UI caches after a policy change. Those requirements
remain open alongside the catalog redaction/coverage work.

File-manager all-target clippy with warnings denied passes for this checkpoint
(`/tmp/portable-drive-noindex-clippy.log`), as do explicit changed-source rustfmt and
diff whitespace checks. The implementation reuses core's policy registry without a
second exclusion mechanism or new dependency. Additional traversal/admission checks
increase existing scanner and decoder CCN; those branches enforce distinct pre-descent,
pre-decode and post-analysis boundaries rather than duplicate traversal algorithms.

The final no-index architecture checkpoint still reports REGRESSION against the
original baseline: eleven net new clone groups (unchanged from the preceding
backup-review checkpoint), 7.19% duplication, average CCN 3.48, maximum 274 and
143 cycles. Current touched hotspots include sample loading (23), audio discovery
(20), audio processing (16), photo discovery (22) and neural batching (17). Their
added policy/symlink boundaries are necessary; broader feature-wide clone and
complexity cleanup remains unfinished. The saved report is
`.fitness/portable-drives-noindex-architecture.json`.


Live-policy follow-up: core exposes an immutable view of its existing bounded policy
cache. Metadata observation stays on the drive-status polling worker, including when
status IPC returns an error. Core reuses the shared inventory identity (device, inode,
size, precise mtime/ctime and mode), rejects non-regular policy registries, preserves
fail-closed malformed/unreadable handling, and normalizes equivalent rule lists to
retain their snapshot identity. The first observed empty policy leaves existing views
alone; unavailable or changed policies generate a UI invalidation once per observation.

The file-manager handoff clears Shelf preview caches and retires photo similarity
jobs/features. Audio discovery cancels its active index and refreshes the current map
with a new generation, rejecting old folder completions. Explicit playback, the sample
bank, collected Shelf items and accepted save/send completions retain their owners.
This is observation-driven through the existing periodic status worker; it does not
claim synchronous notification at the instant another process replaces the policy.
Broader search/answer/image-order retirement remains under item 6.3, along with aliases.


Disposable-guest checkpoint: `6b876b69` adds a reusable QEMU/KVM runner and native
FAT32/exFAT/NTFS fixture script. This host's kernel/modules and signature-verified
temporary QEMU/BusyBox/ntfsprogs packages boot successfully. Host `/usr`, repository
code and optional tools are read-only exports; the guest has no network or host block
devices, and its writable loop images live in guest RAM. No live daemon was restarted
and no attached user media were mounted or written.

Native format/write/unmount/remount probes pass for all three drivers. An injected
failed command is rejected even though QEMU exits zero; an injected sleep produces a
retained timeout report after its first mounted filesystem. Ordinary host execution
is refused before fixture creation. See `scripts/drive_tools/VM_TESTING.md` and the
three reports under `/tmp/portable-drive-vm-harness-{smoke,refusal,timeout}`. These
prove the environment, not application sync, backup, catalog or authorization behavior;
those acceptance cases remain unfinished. The harness's five Python functions have
maximum CCN 10 and introduce no reported clone in the scripts measurement. The full
feature checkpoint remains REGRESSION: eleven net new clone groups, duplication
7.18%, average CCN 3.48, maximum 274 and cycles 143. Reports:
`.fitness/portable-drive-vm-harness-measure.json` and
`.fitness/portable-drives-vm-policy-architecture.json`.

Live-policy validation: all seventeen policy-focused file-manager tests pass against
the final core implementation, and the complete library suite passes 975 tests with
six intentionally ignored. These include immutable/equivalent/malformed/removed
registry snapshots, policy handoff despite failed status IPC, one-time UI retirement,
rejected stale map completions, retained Shelf send completion and retained sample-pack
save completion. Changed-source rustfmt and whitespace checks pass. Logs:
`/tmp/portable-drive-live-policy-tests-final.log` and
`/tmp/portable-drive-live-policy-files-tests.log`. All-target clippy and rendered API
documentation remain to be checked before the final feature gate; the current backend
native-test compilation is still in progress.


Native filesystem checkpoint: the final isolated guest run passed eight backend
cases on each of FAT32, exFAT and kernel NTFS3. File and directory names share one
scenario table; every successful copy verifies the actual literal directory entry
and payload, rather than relying on alias lookups. The tests reproduced NTFS3
staging rename silently installing a basename prefix and FAT32/exFAT dropping a
trailing dot. Pinned-mount filesystem checks now refuse those ambiguous paths;
ordinary Unix colon/trailing-dot/trailing-space names remain usable. No attached
user medium or host mount/elevation operation was used.

Evidence: `/tmp/portable-drive-vm-native-app-final/report.json` and `guest.log`.
Before combining the equivalent file/directory cases, ordinary backend tests passed
64 tests with 23 explicit fixtures ignored. Core/backend/file-manager all-target
clippy passed with warnings denied; final consolidated-test clippy is still to run.
The original-baseline architecture gate remains REGRESSION: duplication 7.30% to
7.18%, average CCN 3.44 to 3.48, max 274 and cycles 143 unchanged, twelve net new
clone groups. Common filename scenarios were consolidated; remaining short conflict
assertions retain independent native and ordinary regression coverage. Raw report:
`.fitness/portable-drives-native-names-architecture.json`.


Image-admission checkpoint: the existing FAT32 single-file limit is now shared by
ordinary copies, image review and image execution. Real FAT32 fixtures prove that
both reviewed and direct service requests refuse a 4 GiB image before unmounting,
while execution refuses before invoking source validation or copying. The exact
maximum of 4,294,967,295 bytes passes the filesystem-size check; free-space
admission remains separate. No incomplete image or backup bucket is created.
Evidence: `/tmp/portable-drive-vm-fat-image-size/report.json` (the FAT32-specific
assertions return early on exFAT/NTFS3). All 64 ordinary backend tests pass, with
25 explicit fixtures ignored. All twelve core doctests pass; rendered docs and
post-change clippy are still pending.


Authorized imaging checkpoint: `/tmp/portable-drive-vm-authorized-images-final/report.json`
passes all three GPT partition profiles using real guest UDisks and PolicyKit.
A UID-65534 child proves actual NotAuthorized denial with an explicit execution
marker. An open source file proves busy-unmount refusal. Successful images have
exact partition sizes and independently checked full-device SHA-256 values.
Read-only loop mounts supply original file bytes and reject writes with EROFS;
a second backup restores the original mount and leaves the first image unchanged.
A replacement block node with the same rdev is refused, as is an authorized
file descriptor with a mismatched kernel disk sequence.

These tests exposed and fixed the incorrect UDisks Manager object path and an
incorrect full-file timestamp comparison for block nodes. UDisks/udev update node
mtime/ctime while retaining the same inode and device. The O_PATH admission pin,
mount/object identity, block type, rdev and authorized BLKGETDISKSEQ remain checked;
ordinary-file fingerprints retain their full revision checks. Existing replacement
and namespace/disk-lifetime tests remain intact. Ordinary backend tests: 64 pass,
25 ignored; core/backend/file-manager all-target clippy passes with warnings denied.
Core doctests pass all twelve examples, and `cargo doc --no-deps` renders the
immutable policy API with its resolved Arc link and no warnings.

The original-baseline architecture comparison still reports REGRESSION: duplication
7.30% to 7.18%, average CCN 3.44 to 3.48, max 274 and cycles 143 unchanged, twelve
net new clone groups. This checkpoint adds no new reported hotspot. The remaining
branch-wide architecture review is still open. Report:
`.fitness/portable-drives-native-images-architecture.json`.


Image/catalog-provider checkpoint: the current helper build and complete guest
flow pass in `/tmp/portable-drive-vm-image-catalog-final/report.json`. Each source
profile exercises exact image/manifest checksums, the captured Drive record and
published current-image pointer, live FUSE metadata while the source is unmounted,
image-backed payload reads, EROFS, ENOMEDIUM after provider retirement, and explicit
catalog unmounting before source remount. The guest now supplies util-linux's
`/bin/umount` path because fusermount3 uses options absent from BusyBox umount.
Core/backend/file-manager all-target clippy passes again with warnings denied;
changed Rust files pass rustfmt checks, and Python/shell syntax checks pass.

**Still unfinished:** UDisks on this system selects exFAT FUSE when restoring or
mounting an image. It reports zero fractional mtime where the original kernel
exFAT mount reported 120 ms. Metadata-only catalog entries with that precision
loss are rejected with ESTALE; whole-second entries remain readable. The native
fixture explicitly exercises both outcomes rather than silently relaxing revision
validation. This does not establish full cross-driver catalog compatibility, and
that requirement remains open alongside the other rows. The source files and
images still retain their original bytes.


The final image/catalog architecture checkpoint retains the same material gate
result: REGRESSION, twelve net new clone groups, duplication 7.18%, average CCN
3.48, max 274 and cycles 143. The native image/provider test adds no new reported
hotspot or clone group. Raw report:
`.fitness/portable-drives-image-catalog-architecture.json`.


Request-admission checkpoint: retained mutations now share one durable UUID namespace
for client-chosen and legacy server-generated identities. SQLite commits the
operation and SHA-256 fingerprint of the typed request together under the existing
admission lock. Matching retries return the existing ID before consuming a backup
review; changed parameters, missing records and unbound older operations fail
closed. Known queue rejection atomically removes both new records and restores the
review. If cleanup itself fails, a terminal failed operation is retained. Replaying
an unfinished record with no live owner marks it interrupted without executing it.

Files retries one transport failure with an identical SubmitDrive envelope, while
server errors and direct status/review/cancel controls are not repeated. The CLI
accepts an explicit --request-id and reports its generated identity if a reply is
lost. The real daemon dispatch, CLI parser, lossless protocol roundtrip and the
owned IPC fixture cover this path without touching a user daemon or device.

Evidence: `/tmp/portable-drive-admission-ipc-final.log` loses the first socket reply,
repeats it through twelve concurrent connections, checks one complete backup with
its original bytes, refuses changed parameters, restarts the host and obtains the
same completed operation/version. Backend fault fixtures cover rollback and failed
cleanup, pending and terminal replay, restart and live orphan recovery. Before consolidating the two ownership-loss scenarios, full
checks passed 71 backend tests (25 explicit fixtures ignored), 977 file-manager tests
(six ignored), 448 core tests (three ignored), all nine core IPC tests, the CLI parser
and daemon dispatch tests, and twelve doctests. The final consolidated suite passes 70 backend tests (25 ignored), with both
restart and live-owner-loss branches still executed. The current all-target build
and clippy (warnings denied) pass across backend, core, file manager, CLI and daemon.
Rendered submit/constructor/classification documentation was inspected, including
its resolved Self::request link; rustfmt and Python compilation checks pass.


Final admission evidence: `/tmp/portable-drive-admission-cli-ipc.log` contains two
passing owned socket tests. The second forwards the actual CLI request to the host
but discards its acknowledgement, verifies the CLI prints the request identity,
and retries the same command successfully without another operation. The first
also replays a consumed backup review through the actual CLI after host restart.
Native FAT32/exFAT/NTFS image, restoration and catalog-provider fixtures pass again
in `/tmp/portable-drive-vm-admission-images/report.json`; the separately documented
exFAT fractional-timestamp limitation is unchanged.

The original-baseline architecture result remains REGRESSION: duplication 7.30% to
7.17%, average CCN 3.44 to 3.48, max 274 and cycles 143 unchanged, twelve net new
clone groups. The admission implementation introduces no reported hotspot or clone;
shared cold/live ownership-loss scenarios removed the extra test clone. The broader
architecture gate remains open. Report:
`.fitness/portable-drives-admission-final-architecture.json`.

## Image state across real reboots

New image effects persist an origin before entering native authority: a non-nil
boot UUID, known namespace and optional application-scoped SHA-256 fingerprint
of the configured machine ID. The origin file read runs on the retained worker,
outside SQLite's writer. Raw machine IDs are not persisted. Attachment records
retain the same host context. Optional fields decode older records conservatively;
the registry stays at version 3 and catalog/backup formats do not change.

A different kernel boot on the same identified host proves that the old kernel
mapping cannot still exist. Shared image evidence validates backup identity,
attachment origin and any recorded view before retiring only runtime metadata.
The transaction rechecks exact header/view/attachment values and any control
owner, clears the backup's mount/loop fields and removes its view, attachment,
journal and associated recovery notice together. Standalone attachments defer to
an existing journal. No old image/view/device path is opened, no native authority
is replayed, no reused loop is detached and no payload is removed. A legitimate
partial unmount may have a cleared header mount alongside its prior matching
view; live provider validation remains stricter. Existing policy refresh releases
the temporary whole-root optional-indexing barrier after recovery completes.

Current-boot attachments are excluded from the maintenance SQL selection; 2,202
such rows do not postpone an old record behind status pagination. Explicit
controls refuse to replace a known previous-boot origin before recovery, including
unidentified-host records which must remain protected. The worker repeats its
admitted-input check after origin binding. INSERT/UPDATE trigger cases prove
that both an admission-time replacement and a replacement during binding cause
zero native calls. Other ordinary tests cover scoped host derivation, unknown or
inconsistent origins, partial views, transactional rollback and changed evidence.
The backend passes 268 tests with 116 opt-in cases ignored in
`/tmp/portable-drive-image-boot-backend-final.log`. Affected backend/Files/CLI/daemon
all-target Clippy and runtime builds pass in
`/tmp/portable-drive-image-boot-clippy-final.log` and
`/tmp/portable-drive-image-boot-build-final.log`.

The new fixture retains its registry and images on an explicitly owned, pinned,
bounded regular virtual disk across two actual QEMU kernel boots. Only guest
filesystems are mounted. It creates three real states per source format: a
LoopSetup whose reply is deliberately not recorded, a ready read-only image and
a partial unmount blocked by another raw-device reader. After reboot it reuses
all recorded loop numbers for unrelated fixture files, starts the daemon without
native replay authority, waits for automatic metadata/policy recovery, checks
all image hashes and verifies every unrelated mapping and its bytes survive.
Both phases pass on FAT32, exFAT and NTFS in
`/tmp/portable-drive-image-boot-reboot-v2/{prepare,recover}/report.json`.

Disabling only the previous-boot retirement proof fails at the intended recovery
check on FAT32 and NTFS in
`/tmp/portable-drive-image-boot-negative-v1/recover/report.json`. Its exFAT attempt
encountered an earlier failed case's still-attached test device and is not counted
as evidence. An isolated exFAT rerun fails at the intended check in
`/tmp/portable-drive-image-boot-negative-v1/recover-exfat/report.json`.
These are expected failing controls, not successful acceptance runs. Restoring
the fix recovers all three formats from that same persisted negative-control
state in a later real boot:
`/tmp/portable-drive-image-boot-negative-v1/recover-repaired/report.json`.
All reports complete without a timeout. The final source additionally passes
12 native image/control/provider test invocations with ordinary destinations and
nine with Btrfs destinations in
`/tmp/portable-drive-image-boot-final-vm-native/report.json` and
`/tmp/portable-drive-image-boot-final-vm-btrfs/report.json`.

The Python disk-pin tests pass for pathname replacement, symlinks, FIFOs,
directories, short files and hardlink aliases. The pin is closed after the actual
QEMU process exits, including command/log setup failures. Python compilation,
shell syntax, changed-source rustfmt and whitespace checks pass. Test support is
committed separately as `c8c1f511`.

The local architecture comparison adds 823 NLOC, 32 net functions and 144
aggregate CCN relative to `pre-image-setup-recovery`; average/max CCN remain
3.50/274. Clone groups, cycles and duplication remain 4,321, 144 and 6.93%.
Consolidating shared evidence checks and guest helpers removed the initially
reported new hotspots and five net clones. No new production hotspot remains.
The tool still labels the aggregate growth REGRESSION and lists unchanged clone
regions in touched files; this growth implements the recovery proof and real-boot
failure fixtures. Report: `.fitness/portable-drives-image-boot-local.json`.
The original whole-branch architecture and final workspace gates remain open.

This is progress, not plan completion. Unknown current-boot outcomes cannot be
attributed from a same-user loop/image match alone: UDisks LoopSetup has no
request nonce in its returned object. Legacy records, missing host context and
inconsistent origins therefore remain protected rather than adopting or deleting
unidentified mappings. The remaining provider, identity, interruption, UI and
resource requirements above keep their original scope.

## Native reconnect and cloned-partition checkpoint

`service::tests::native_reconnect::native_reconnect_preserves_offline_edits_and_suspends_cloned_partition_ids`
uses a clean copied GPT image with a fresh partition UUID inside the disposable
native-filesystem guest. The runner's source is unmounted before copying and
restored immediately afterward. The same headless service stays running through
safe eject, detachment, relocation, offline edits, remount and clone ambiguity.
All loop devices, images and namespace mounts belong to this fixture; no host
block device or privileged host mount is used.

The fixture ejects through the daemon so its retained write/read owners retire
before normal unmount. It reserves the old loop number with an unrelated blank
fixture, then reattaches the same partition at a different device path. Another
private mount namespace performs the portable-side offline edit while the live
owner's namespace still observes an unmounted partition. Both report edits keep
their previous modification times and their ten-byte lengths. Local and portable
one-sided additions and a local deletion are also made while disconnected.

Remounting at a different directory converges automatically, without an explicit
Sync request: both complete conflict variants and one-sided additions exist on
both sides, the deleted file is restored under the default policy, and each
original retains its own edited contents. Persistent enrollment ID/evidence and
one conflict survive subsequent comparisons. Assertions verify changed device,
kernel disk sequence and mount path with unchanged stable identity/evidence.
Parent-drive capacity matches the complete GPT image and the selected partition
retains its distinct reported capacity, filesystem UUID and layout facts.

A second clean snapshot is attached with the same partition UUID. Discovery
reports two ambiguous entries. Before any explicit retry, automatic reconciliation
records the ambiguity; it does not install the queued local file. Explicit Sync
also refuses. The cloned raw image remains byte-for-byte unchanged. Detaching
only the clone automatically resumes synchronization to the remaining partition.

The final source passes all three formats in
`/tmp/portable-drive-native-reconnect-final/report.json`, with no timeout and a
successful QEMU exit. FAT32, exFAT and NTFS3 take 17.44, 16.09 and 16.03 seconds
respectively. `NATIVE_RECONNECTED_DEVICE` markers show the actual old/new device
and mount paths. The earlier corrected fixture also passes all three formats in
`/tmp/portable-drive-native-reconnect-v2/report.json`. The first fixture attempt
used ordinary unmount despite retained owner handles and copied mounted NTFS;
its busy/dirty-image failures in `...-v1/report.json` are not accepted evidence.

The ordinary backend passes 268 tests with 117 opt-in cases ignored in
`/tmp/portable-drive-native-reconnect-backend-final.log`. Backend all-target Clippy
passes in `/tmp/portable-drive-native-reconnect-clippy-final.log`. The shared test
enrollment helper now selects the addressed drive/subtree/local pair rather than
popping an arbitrary status row; native, ordinary and unavailable-root fixtures
reuse it. Changed-source rustfmt and whitespace checks pass.

Relative to `pre-native-drive-reconnect`, the architecture report adds 335 NLOC,
13 functions and 25 aggregate CCN, entirely in test support. Average/max CCN,
duplication, clone groups and cycles remain 3.50/274, 6.93%, 4,321 and 144. There
is no new production hotspot; consolidating enrollment removed the initial new
clone. The tool still classifies the aggregate test growth as REGRESSION and
lists unchanged touched-file clone/cycle regions. Report:
`.fitness/portable-drives-native-reconnect-local.json`.

This closes the specific changed-device-path requirement in 1.1 and strengthens
clone and reconnect evidence in 1.2/2.2/2.7/7.2. It does not prove physical removal
during accepted writes, fallback enrollment disclosure, failed inventory probes,
or every remaining interruption requirement. Those items remain open.

## Filesystem fallback checkpoint

`Drive::backup_bucket` now owns the existing stable naming rule shared by the
backend and file manager: an available PARTUUID takes precedence, otherwise the
name is `fs-{filesystem UUID}`. It validates a single ASCII directory component
without accessing a filesystem. Empty, absolute, traversal, separator, NUL and
non-ASCII identifiers are rejected; an invalid selected PARTUUID cannot redirect
creation outside the destination. Neither UUID returns no stable key, retaining
the existing per-explicit-backup unidentified-directory behavior. On-disk bucket
names, protocol representation, registry and manifest versions remain unchanged.
The shared naming change is committed as `f48f1130`.

The file manager previously browsed the overall backup root for filesystem-UUID
media even though the backend wrote to its `fs-UUID` child. Browse now uses the
shared rule. Pairing and backup review disclose a missing partition UUID, the
filesystem UUID and the persistent drive identity; review shows the exact backup
folder. Explicit Continue/Start remains the enrollment/backup action, with no
new confirmation step or startup backup-directory prompt. Pairing is disabled
for ambiguous identities or when both UUIDs are missing; the backend independently
refuses the latter before creating a target directory or pair record.

The native fixture uses actual whole-volume FAT32, exFAT and NTFS3 loops with no
partition table. Its owned inventory seam supplies their observed UUID/mount
facts to the normal headless service. It verifies that discovery alone starts
neither enrollment nor backup; explicit enrollment performs union, and explicit
backup-directory selection is remembered. After actual service shutdown/restart,
the same pair and evidence remain, both backup versions share the same `fs-UUID`
parent, old bytes remain intact and checksummed manifests keep PARTUUID absent.
Source directory entries contain only the intended user files, with no local
baseline, manifest or repository metadata added to the media. All three cases
pass without a timeout in `/tmp/portable-drive-fallback-native-v1/report.json`.
This is filesystem/identity persistence evidence, not a new physical-hotplug claim;
the preceding native GPT reconnect/clone checkpoint supplies that distinct gate.

The core drive subset passes 15 tests (one unrelated opt-in case ignored) in
`/tmp/portable-drive-fallback-core-v1.log`. Files passes 15 drive tests in
`/tmp/portable-drive-fallback-files-tests-v1.log`. The backend passes 269 tests,
with 118 opt-in cases ignored, in
`/tmp/portable-drive-fallback-backend-final.log`. Core/backend/Files/CLI/daemon
all-target Clippy, including `clip-drives/test-support`, passes in
`/tmp/portable-drive-fallback-clippy-v1.log`. Runtime builds pass in
`/tmp/portable-drive-fallback-runtime-build-v1.log`. The final fixture startup
refactor separately builds and passes Clippy in
`/tmp/portable-drive-fallback-fixture-{build,clippy}-v2.log`.
Core documentation builds with warnings denied in
`/tmp/portable-drive-fallback-doc-v1.log`; the rendered API contract is checked.

The test-support fixture's optional `--filesystem-identity` mode supplies an
absent PARTUUID without changing production discovery. Both private dark/light
Files scenarios pass with 31 captured observations each in
`/tmp/portable-drive-fallback-ui-{dark,light}-v4/report.json`. They explicitly
pair through the GUI, preserve the initial union, cancel a first lazy backup
review without setting its preference, then create the file backup. The review
shows the filesystem identity and `fs-fixture` folder. Image review also remains
readable and cancelable. Browse enters the actual saved bucket. Source removal
and return preserve the pairing, and a real fixture-service restart preserves
its pair ID, selected backup directory and subsequent version parent.

A filename alone could also be visible in a child folder preview. The final
address-field oracle therefore reads only the rendered address bar. It is applied
to both actual Browse and post-restart captures in both appearances, asserting
exactly `.../fixture/backups/fs-fixture`; results are in
`/tmp/portable-drive-fallback-address-proof.json`. These exact address assertions
are now part of the scenario. Pair, review and Browse captures are also visually
inspected in both appearances, with all actions visible. The initial UI attempts
failed for missing OCR environment configuration, a small-button lookup and a
wrapped-label OCR expectation respectively; `...-v1`, `...-v2` and `...-v3` are
not counted as passing scenarios. The accepted runs use the existing local
`/tmp/little-clip-tessdata` through `TESSDATA_PREFIX` and verify the rendered button
and menu text rather than guessing an unobserved control location.

The local architecture comparison against `pre-drive-fallback-identity` adds
350 NLOC, ten net functions and 40 aggregate CCN. Average/max CCN remain 3.50/274;
clone groups and cycles remain 4,321 and 144. Duplication changes from 6.93% to
6.92%. There is no new production hotspot. Separating fixture startup arguments
from its IPC loop reduces that existing example main from CCN 24 to 23 instead
of increasing it to 27. The tool still labels the aggregate feature/test growth
REGRESSION and lists unchanged clone/cycle regions in touched files. This growth
covers the shared identity rule, disclosure, native persistence and UI navigation
oracles. Report: `.fitness/portable-drives-fallback-identity-local.json`.

This closes the explicit fallback-disclosure/enrollment requirement in 1.2.
Other incomplete identity, interruption, resource, provider and UI rows retain
their original requirements. Final workspace and whole-branch architecture gates
remain open.

## Live configuration and retained RAM checkpoint

The daemon's `ReloadConfig` previously discarded the drive admission response and
reported all configuration applied. It now names the accepted asynchronous
operation and directs the caller to `clipctl drives status`. Admission failure
reports that the other application settings applied while drive settings did
not. An unavailable optional drive service is disclosed without preventing the
other application settings from being reloaded. The wire variants remain the
existing Success/Error responses; the IPC handler never waits for destination
validation to finish.

The new daemon test uses its actual Unix-stream IPC handler and private isolated
configuration. A malformed RAM limit is accepted as a job, then fails without
changing drive settings; a subsequent valid limit completes. Both receipts name
their retained operation. Closing drive admission produces an explicit partial
reload error while the independent history setting still applies. The optional
unavailable-service receipt is also checked. All 37 daemon main tests pass:
`/tmp/portable-drive-config-reload-daemon-all-v2.log`.

The public configuration matrix submits fifteen invalid field values and checks
unchanged runtime/durable settings before any new backup destination is created.
The backend suite passes 270 ordinary tests, with 119 environment-dependent tests
explicitly ignored: `/tmp/portable-drive-config-quota-backend-v2.log`.

The bounded-RAM native fixture runs one explicit test for each FAT32, exFAT and
NTFS source. Two dirty paused RAM copies remain readable/writable while five
otherwise valid quota reductions are refused: per-session bytes, aggregate
bytes, per-session inodes, aggregate inodes and session count. Saved settings,
paths, reservations, pause/deletion decisions and an open file's identity remain
intact. Exact retained limits are accepted. Changing the RAM directory affects a
new third copy, while old views keep their locations. A raised available-memory
minimum and lowered drive-capacity threshold refuse new admissions but permit
existing copies to flush. The newly accepted catalog limit produces an explicitly
partial one-entry catalog. Three actual file backups use the new destination;
explicit retention leaves two versions and protects current. Restart loads the
saved TOML configuration and reopens all three copies with their data and policy
intact, before explicit cleanup.

Accepted native evidence is
`/tmp/portable-drive-config-quota-native-v2/report.json`: success=true,
timed_out=false, QEMU exit 0, three executed/passed tests, fifteen named quota
refusals, and all three filesystem results 0. The first VM run selected an older
Cargo artifact and executed zero matching tests; it is rejected as acceptance
evidence. The corrected invocation verifies the exact test appears in the chosen
binary's listing before boot, and the resulting log verifies three executions.
No host mount, block device or attached removable disk is used. The typed TOML
fixture adds only a development dependency on the existing workspace TOML version.

Affected all-target Clippy with the fixture feature and warnings denied passes:
`/tmp/portable-drive-config-reload-clippy-v1.log`. The daemon builds successfully:
`/tmp/portable-drive-config-reload-build-v1.log`. Changed Rust files pass rustfmt
and the diff passes whitespace checks.

Architecture comparison against `pre-drive-config-reload-evidence` adds 526 NLOC,
13 functions and 32 aggregate CCN. Average/max CCN stay 3.50/274, duplication stays
6.92%, and cycles stay 144. There is one new clone group: four lines of Unix-stream
test connection setup shared with the existing history-reload test, reported
with surrounding context as seven lines. The new test already reuses the existing
IPC serializer/reader and isolated configuration harness; no second protocol or
production mechanism was added. A separate wrapper solely for these four setup
lines would expand the test interface without simplifying behavior. Other
reported clones are unchanged regions in touched files; the reordered cycle
members do not establish new cycles. No new hotspot is introduced. Local report:
`.fitness/portable-drives-config-reload-local.json` (the tool classification is
REGRESSION for that test setup clone). This closes configuration item 1.3; the
remaining resource-pressure, interrupted-operation, provider, UI and final
whole-branch gates keep their existing scope.

## Confirmed synchronization receipts checkpoint

Operation `files`/`bytes` previously mixed scan and copying progress. Explicit
reconciliation now retains a separate optional `sync_completion` summary and
per-path `sync_receipts` rows. Confirmed installs/removals, their destination side,
raw relative path, resulting fingerprint and installed bytes commit with the
common baseline in one existing SQLite FULL-synchronous transaction. Multiple
directory removals share that transaction. No file I/O happens while it is held.
Inventory progress cannot overwrite the summary, and a later initialized
catch-up pass adds to the same summary rather than resetting it. This adds no new
mutation mechanism, worker pool or dependency.

Receipts are confirmed lower bounds. A file installed before a failed baseline
or receipt transaction is retained but remains unconfirmed. Restart retains the
old operation and fresh reconciliation compares both sides before retrying;
an equal unconfirmed file need not be replaced or attributed to the new job.
Missing or finished operation owners refuse entry before the reconciliation
starts mutating. Conflict variants without a common baseline, RAM exports and
backup-item journals remain separate unfinished work. No receipt is promoted
into provider-revision evidence or source payload metadata.

The existing baseline interleaving fixture now tests six failures in each copy
direction with both absent and replaced destinations: cancellation, source
loss, source edit, destination edit, baseline transaction failure and receipt
transaction failure. The last two occur after file B is actually installed.
Only file A's baseline/receipt/summary are durable, B's old baseline is preserved,
and reopening/reconciling preserves already installed descriptors. Separate
checks cover file/directory deletion receipts and lossless non-UTF-8 path bytes.
Four owned child workers are killed after the first confirmed installation;
actual service startup marks their operations interrupted with the same summary
and receipts, and retry preserves the installed file. These are storage-worker
crash checks, not claims of physical-device power-loss testing.

A public Pair/Sync fixture injects a receipt failure after B is installed, checks
the failed paused enrollment and confirmed A, restarts the service, then verifies
that a new job confirms only C. The original failed job keeps its total, B is
recognized as equal and the held A descriptor keeps its FileSource revision.
RAM population tests now create an admitted-operation fixture and verify totals
across one-pass negative control, initialized catch-up, failure and resume.
The explicit metadata-size report accounts for receipt payloads separately from
optional catalogs, including raw path lengths, null deletion fields and decimal
counter lengths, without mutating the source or registry.

Native evidence is `/tmp/portable-drive-sync-receipts-native-v2/report.json`:
success=true, timed_out=false, QEMU exit 0 and all FAT32/exFAT/NTFS results 0.
Each filesystem runs five baseline/receipt tests, one public-job test and two
real RAM-population tests: 24 top-level passes, 72 fault cases and 12 killed
workers in total. The child-only probe is ignored in the ordinary test listing
and invoked explicitly by its owning parent. Test names were verified in the
selected Cargo binary before boot, and nonzero execution counts were checked
afterward. No host privileged mount, raw device or attached media is used.

Backend final ordinary checks pass 275 tests, with 120 environment-dependent
tests explicitly ignored:
`/tmp/portable-drive-sync-receipts-backend-final-v3.log`. Daemon main tests
pass all 37: `/tmp/portable-drive-sync-receipts-daemon-check-final.log`.
Core drive tests pass 16 (one environment-dependent ignore) and Files drive
tests pass 15: `/tmp/portable-drive-sync-receipts-host-v1.log`. This includes the
legacy-operation serialization check: old progress stays separate from unknown
completion and new summaries round-trip. Runtime and fixture builds pass in
`/tmp/portable-drive-sync-receipts-{runtime,fixture}-build-final.log`.
Additive receipt-schema migration is tested against registry versions 1–3,
preserving their raw baselines and legacy operation JSON without inventing
confirmed totals. Strict core rustdoc generation passes and renders the new
`SyncCompletion` type: `/tmp/portable-drive-sync-receipts-core-doc-final.log`.
Final daemon and fixture builds pass in
`/tmp/portable-drive-sync-receipts-{daemon,fixture}-runtime-final.log`.
Named-event options retain the original forced-fresh directory fallback; the
poisoned-cache tests now deliberately request reuse and still prove fresh scans.
Changed Rust files pass rustfmt and the diff passes whitespace checks. The
acceptance script passes Python compilation.
Affected all-target Clippy, including the fixture feature and warnings denied,
passes in `/tmp/portable-drive-sync-receipts-clippy-final-v3.log`. Its first run rejected
one complex test tuple type; the test now directly verifies SQL null deletion
fields instead of nesting two unnecessary Options.

Private Files acceptance passes 33 observations in each appearance:
`/tmp/portable-drive-sync-receipts-ui-dark-v1/report.json` and
`/tmp/portable-drive-sync-receipts-ui-light-v2/report.json`. Actual Jobs captures
show **Confirmed common writes: 4 installed · 0 removed · 112 bytes**, with its
exclusion explanation wrapped inside the dialog and scan progress separately
labelled. IPC checks match those counts. The scenarios continue through lazy
backup cancellation/publication, exact filesystem-UUID bucket browsing, drive
removal/return, service restart and a second backup. Both retained current
references include the reconnected edit; supplementary proof is
`/tmp/portable-drive-sync-receipts-ui-proof.json`.
The first light run passed the receipt view but failed its final visibility
oracle because an inline SQLite preview pushed `current-files.json` below the
viewport. The corrected oracle checks the exact displayed address and current
reference's new version/path on disk; it does not require an off-screen row.
Both theme screenshots were visually inspected. The backend is committed as
`e8a0d5fe`; the display/acceptance changes are a separate reviewable commit.

The local architecture comparison against `pre-drive-sync-receipts` adds
623 NLOC, thirteen functions and 70 aggregate CCN. Average/max CCN remain
3.50/274; duplication changes 6.92%→6.91%, clone groups remain 4,322 and cycles 144. Existing
`changed` and `synchronize_with` each gain one fallible operation-owner check
(CCN 22→23 and 31→32). That required ownership validation is retained; directory
completion instead batches effects with its baseline rather than adding
separate per-root transaction branches. No new production hotspot, clone group
or dependency cycle appears. Reported clones are unchanged regions in touched
files and reordered cycle members are not new dependencies. The tool's aggregate
classification remains REGRESSION for those two required checks. Report:
`.fitness/portable-drives-sync-receipts-local.json`.

Items 1.4, 1.5 and 7.1 remain Partial. Unconfirmed intents, conflict/export/backup
item completion, persistent operation coverage and the other original gates
remain open; confirmed ordinary-sync effects do not close those broader scopes.

## Native full/read-only RAM writeback checkpoint

The existing full-media/preflush scenario now reuses an owned source fixture for
either its bounded ext4/FUSE reference or a native guest FAT32/exFAT/NTFS tree.
Native admission uses the actual 256 MiB source/parent capacity from the guest.
The ordinary reference still reserves space outside its selected subtree. Native
filler lives inside the private source tree, sorts after the edited file, and is
removed before successful retry. The failed copy must stop before copying that
filler into RAM. The test verifies at most 1 MiB portable free space and more than
the 8 MiB edit's size available in the independent RAM filesystem, avoiding a
false pass from exhausting RAM instead of the portable filesystem.

A second mode uses the existing boot- and mount-identity-checked GuestMount
read-only/remount guard. It changes the actual backing filesystem to read-only
and verifies the kernel flag while deliberately leaving discovery's read-only
field false. The observed EROFS therefore proves filesystem enforcement rather
than only a cached inventory refusal. Visibility of the two existing fixture
methods is widened within the test-only module; no second mount helper or
production mechanism is added.

Both modes exercise the same complete scenario: a paused dirty RAM copy survives
failed explicit flush and failed eject preflush with its original portable file,
full edit, pending work and distinct previous confirmation intact. Staging is
retired and the filler never appears in RAM. No unmount callback is reached while
preflush fails. Freeing space/restoring writability permits verified flush and
clears the pending paths. A later paused edit is actually installed before a held
eject callback; queued discard stays owned, another partition's control remains
responsive, eject finishes and unconfirmed discard still refuses. The RAM view
remains editable after the fixture reports the portable side offline. These
checks cover the preflush/ownership barrier; their final unmount callback is the
existing fixture authority, not a claim of new UDisks or physical-device testing.

Final native evidence:
`/tmp/portable-drive-native-writeback-v2/report.json`. It reports success=true,
timed_out=false, QEMU exit 0 and each native filesystem result 0. All six explicitly
selected tests executed and passed. Logs contain six ENOSPC and six EROFS job
refusals; all three full-media runs report 1,048,576 portable bytes free. All six
RAM runs report enough independent space for the 8,388,608-byte edit. The first
native run also passed; the final run includes the explicit headroom/filler
oracles and the common reference/native diagnostic label. Owned images and
privileged mounts exist only inside the disposable guest. No host mount, attached
card, raw device or system service is changed.

The ordinary FUSE reference also executes and passes:
`/tmp/portable-drive-native-writeback-fuse-reference-v1.log`. Backend ordinary
checks pass 275 tests, with 121 environment-dependent tests explicitly ignored:
`/tmp/portable-drive-native-writeback-backend-v1.log`. All-target backend Clippy
with the fixture feature and warnings denied passes:
`/tmp/portable-drive-native-writeback-clippy-v1.log`. Changed Rust files pass
rustfmt and the diff passes whitespace checks.

Local architecture comparison against `pre-drive-native-writeback-failures`
adds 122 NLOC, seven functions and thirteen aggregate CCN, all in tests. Average
and maximum CCN stay 3.50/274, duplication stays 6.91%, clone groups stay 4,322
and cycles stay 144. The targeted three-file measurement has no hotspot or clone
group. The tool's REGRESSION output points at an unchanged clone in a file with
two visibility edits and reordered members of unchanged dependency cycles;
there is no new duplication or production complexity. Sharing the existing
scenario avoids duplicating its flush/eject/discard assertions for the new
failure mode. Report: `.fitness/portable-drives-native-writeback-local.json`.

Items 3.5, 3.6 and 7.3 retain their remaining interrupted-I/O/transport, cancellation
and mount-option requirements. Full/read-only native proof does not substitute
for removal during an active native write or final whole-branch acceptance.

## Owned USB transport fixture checkpoint

The VM runner now accepts a separate `--removable-disk` owned regular artifact,
exposed through an emulated USB mass-storage controller. It reuses the existing
64 MiB–8 GiB, owner, regular-file, no-symlink and single-link admission and keeps
the descriptor inherited until actual VM exit. State/removable aliases are
refused by retained inode identity. A short mode-private socket carries QMP;
no host USB device, block node, network or elevated operation is admitted.
Explicit guest markers can remove/reinsert only the fixture frontend. The block
backend remains owned and each replug creates a fresh frontend identity.

The controller negotiates capabilities, matches reply IDs, bounds messages and
event retention, and requires the selected frontend's deletion event separately
from command acknowledgement. Consumed or older-generation events cannot confirm
a later removal. Reports retain every control attempt, its frontend, completion
and controller error. Failed or incomplete controls fail the overall report even
if the process/guest markers otherwise appear successful. Ordinary execution
still retains nonzero exit and timeout outcomes; isolating process execution
keeps disk admission and report assembly separate from owned process lifetime.
Protocol/setup references are the
[QMP specification](https://www.qemu.org/docs/master/interop/qmp-spec.html) and
[USB device guide](https://www.qemu.org/docs/master/system/devices/usb.html).
Installed QEMU 11.1.3 device help and actual runtime replies supply the local
property/event evidence.

`vm_usb_probe.sh` formats only the explicit owned artifact as FAT32 and checks
two clean unmount/unplug/replug cycles. Kernel block nodes actually disappear;
the reused `/dev/sda` spelling has disk sequences 1, 2 and 3. UUID, capacity and
payload survive both returns. Four control receipts bind the initial frontend
and two fresh generations. Final proof:
`/tmp/portable-drive-usb-hotplug-generation-final/report.json` and
`/tmp/portable-drive-usb-hotplug-proof.json`. Success=true, timed_out=false,
QEMU exit 0 and all four controls complete.

Negative controls are rejected:
`/tmp/portable-drive-usb-hotplug-duplicate-generation-final/report.json` records
the completed first unplug and refused duplicate, reports its error and reaps the
VM. `/tmp/portable-drive-usb-hotplug-noop-generation-final/report.json` uses an
uncommitted mock that suppresses the mutation; the guest fails its actual-node
disappearance check despite QEMU exiting 0, and the pending control remains
incomplete. Disabling the action therefore cannot produce accepted evidence.
The earlier oversized serial prototype failed before boot and was corrected to
the locally supported serial length; it is rejected as evidence.

Thirteen Python checks pass: eight protocol/controller cases and five
owned-disk/execution cases. They cover event-before-reply ordering, wrong device
and generation, stale consumption, missing completion, foreign replies, explicit
errors, repeated state, controller failure, actual process retirement, timeout,
pinning across pathname replacement and state/removable alias refusal. Logs:
`/tmp/portable-drive-usb-test_drive_hotplug.py-final-v2.log` and
`/tmp/portable-drive-usb-test_portable_drive_vm.py-final-v2.log`. The unchanged
non-USB formatter/remount route also passes all three filesystems:
`/tmp/portable-drive-usb-hotplug-legacy-final/report.json`. An earlier compatibility
command chose `/bin/true`, which is not an initrd applet; its three command
failures were correctly rejected. The corrected `/usr/bin/true` route passes.
Python compilation, shell syntax and whitespace checks pass.

Local architecture comparison against `pre-drive-usb-hotplug-fixture` adds
350 NLOC, thirty functions and 93 aggregate CCN in development tooling/tests.
Average/max CCN remain 3.50/274, duplication 6.91%, clones 4,322 and cycles 144.
There is no newly reported local hotspot or clone. Earlier report-assembly
growth was removed by giving process execution its own tested responsibility;
the final targeted maximum CCN is below the hotspot limit. The tool's aggregate
REGRESSION includes reordered members of unchanged cycles and a recalculated
score for an unchanged vendor chokepoint, outside the modified implementation.
Report: `.fitness/portable-drives-usb-hotplug-local.json`.

This establishes controlled real guest device disappearance/reappearance. The
probe unmounts cleanly before removal; it does not close the active native-write
or application recovery requirements in 3.5/3.6/7.3. Those are the next users of
the fixture, alongside the original unfinished coverage/provider/UI gates.


## Interrupted USB staging recovery checkpoint

The previous status-only turn was no progress. This turn implements and verifies
recovery for a production bug exposed by actual emulated USB removal: a failed
`NamedTempFile` unlink on the absent card left a partial file that the next union
copied into RAM. The failing FAT32 run is
`/tmp/portable-drive-usb-writeback-v2/report.json`; it reached the intended leaked-
staging assertion after native EIO, retained RAM, export and restart. Its later
cleanup panic is not accepted as passing evidence.

Shared checked copies now allow progress receipts to fail before the next payload
write (commit `25613ad6`). A regression proves the first 256 KiB write remains
unpublished and subsequent chunks are not written after a receipt failure.
The Files caller still records ordinary byte progress through that fallible API.

Ordinary sync and conflict-file copies now use a caller-owned local staging
journal. The root primitive owns admitted descriptors, streaming/reflink output,
metadata and installation; it has no Store/sync dependency. The journal commits
a UUID name before exclusive creation, then a separate creation/empty-prefix
receipt. Every completed chunk records its cumulative SHA-256 prefix before the
next write. Successful installation and parent flush retire the record/proofs.
The first intent atomically creates its proof table and upgrades the operational
registry to version 4, which pre-journal daemons do not accept. Backup manifests
and catalogs retain their own existing versions.

Before either a named or complete user reconciliation, pending receipts require
a bounded metadata-only inventory of the affected enrolled root. Known names can
be found after parent renames and ASCII case normalization. Cleanup verifies the
persisted length and checksum, even when the original RAM file has since changed.
Both its original and deterministic quarantine name are known before deletion,
so another interruption during cleanup does not invent a new untracked name.
Uncertain creation, unproven lengths, changed contents, symlinks and duplicate
candidates retain data and stop union; proof failures identify the candidate's
path for review. These are safe refusals, not automatic repair claims.

Host staging tests exercise empty/partial/full prefixes in both directions,
renamed parents, normalized names, subsequent source edits, changed candidates,
creation uncertainty, symlinks, duplicate names, unknown persisted lengths,
quarantine/absent-stage recovery, reopened version-4 state and receipt faults.
The complete backend suite passes 279 enabled tests with 122 opt-in cases ignored
in `/tmp/portable-drive-usb-stage-backend-v5.log`. Shared stream tests pass three
cases in `/tmp/portable-drive-usb-stage-core-v3.log`; the Files transfer suite
passes four existing preservation/cancellation cases in
`/tmp/portable-drive-usb-stage-files-copy-v5.log`. Affected all-target Clippy with
the fixture feature and warnings denied passes in
`/tmp/portable-drive-usb-stage-clippy-v6.log`.

The final native application run passes on vfat, exfat and ntfs3 in
`/tmp/portable-drive-usb-stage-v6-vfat/report.json`,
`/tmp/portable-drive-usb-stage-v6-exfat/report.json` and
`/tmp/portable-drive-usb-stage-v6-ntfs3/report.json`. Each report records exit 0,
no timeout and exactly one completed unplug/replug sequence. The test fsyncs a
1 MiB prefix of an 8 MiB write before requesting actual QMP frontend deletion;
the native write fails with EIO, preserves the original target and old sync
confirmation, and leaves the RAM copy browsable/dirty. Another partition's rule
request succeeds while the writer is held. After further same-file offline edits,
full export and service restart, replug exposes the actual old partial file.
Recovery removes it before union, installs the newer RAM bytes and offline-added
file, and leaves no staging filename in either tree. The verifier and exact test
binary digest are in `/tmp/portable-drive-usb-stage-v6-proof.json`.

The existing native full-media and kernel-read-only writeback/eject fixtures also
pass again with the new journal on all three source formats (six test
invocations) in
`/tmp/portable-drive-usb-stage-v6-pressure-regression/report.json`. The guest exits
0 without timeout; every filesystem reports two passed tests and the expected
ENOSPC/EROFS refusals before successful retry.

The first exFAT attempt selected the tool tree's userspace mount helper and failed
its read-only-to-writable remount; that failed run is not kernel-driver evidence.
The guest now uses `mount --internal-only`, and the Rust fixture checks the actual
mounted filesystem before writing. All final runs use the specified kernel
filesystem. No host block node, privileged mount or system service is used.

Architecture review first found new recovery hotspots (CCN 26 and 18) and two
repeated fixture blocks. Recovery now owns its two snapshot lifetimes across a
bounded receipt walk, separates ownership/content attestation from deletion, and
shares write/confirmation fixture setup. No newly introduced function exceeds the hotspot threshold after those
revisions; clone-group and cycle counts are unchanged. The existing shared
stream gains one fallible-progress branch (CCN 16 to 17), which Valknut also
flags as a newly classified high-complexity entity. Aggregate growth at the final reviewed revision
is 1,073 NLOC, 41 functions and 160 aggregate CCN; average/max CCN remain 3.50/274,
duplication changes 6.91% to 6.90%, and clones/cycles remain 4,322/145. Required
fallible-receipt handling and pre-scan recovery add branches to existing shared
stream/named/full-sync functions. The tool still reports REGRESSION, including
reordered unrelated cycles; the feature-wide architecture gate remains open.
Its apparent `install` improvement conflates two same-named functions and is not
claimed as a measured simplification. Report:
`.fitness/portable-drives-usb-stage-final.json`.

Items 1.4, 3.5, 3.6 and 7.3 remain Partial. This covers ordinary/conflict regular-
file staging and controlled transport removal, not every persisted torn length,
electrical power failure, directory/link mutation, second-removal cleanup,
cancellation/eject/discard combination or conflict/export/backup item receipt.
The other provider, identity, UI and final acceptance gates remain unchanged.

## USB cancellation and second removal

The final matrix runs four scenarios on each of FAT32, exFAT and NTFS3. All
12 guests returned successful test and process results. The reports and logs
are in `.fitness/evidence/portable-drive-usb-cancellation-final/`.

- Unplug during a held write and check failed writeback, failed queued eject
  and refusal of unconfirmed discard.
- Cancel a held write and its queued eject and confirmed discard. Unplug and
  check that all three return cancelled and leave RAM intact.
- Reload settings while holding eject preparation, verify that the resulting
  admission refusal leaves zero writes and no staging, then retry. Cancel that
  eject while its preflush is writing and verify that unmount is never called.
- Unplug during the recovery of a prior interrupted write, after the partial
  file has been renamed to its recorded quarantine name. Verify that the name
  survives replug and the next sync removes it. Both removal events and both
  returns are recorded by the host controller.

Every case retains subsequent offline edits and export, verifies the original
file before writing on reconnect, and compares the persisted terminal results
before and after the successful retry. The second-removal checkpoint fsyncs
the file and parent and calls syncfs before requesting removal. Parent fsync
alone left the quarantine entry absent after a test removal on NTFS3. The
fixture also retires the old mount guard before remounting, because mount IDs
can be reused once the old device disappears.

The test hook is compiled only into the Rust test binary. The local duplicate
check against the prior revision reported zero new clones in `clip-drives`.
The architecture service measured the test hook as one added branch in
`remove_verified` (CCN 15 to 16). Its duplication and structural analyzers
could not initialize against the host Node library version, so their
repository-wide comparison remains open.

## Durable write receipts during partition preflush

Eject, image backup and quiesced file backup use the same reconciliation
receipts as Synchronize. The accepted parent operation owns preflush receipts.
Pair failure and pause policy still treats preflush separately from an explicit
Sync request. Jobs labels eject requests as Eject drive.

The native cancelled-eject case now installs one earlier file and interrupts
staging of the next. It checks that the original destination of the interrupted
write survives, the earlier file has its full bytes after replug, and precisely
one receipt names the earlier path, pair and target side. It then compares the
cancelled operation with the original terminal record after daemon restart and a
successful retry. FAT32 initially returned an empty earlier file after unplug
even though its receipt recorded the full size. The shared copy now syncs the
retained installed file handle after rename and flushes its parent before
returning success. The three native cases passed with this change. Reports are
in `.fitness/evidence/portable-drive-preflush-receipts-post-sync/` and the
original FAT32 failure is in `.fitness/evidence/portable-drive-preflush-receipts/`.

The backend suite passed 279 tests with 125 opt-in cases skipped. The architecture
comparison reports no new complexity hotspot. Its repository-wide structural
and duplication checks still need a working Node runtime in the service's
environment. The local `clip-drives` duplicate comparison reports no new clones.

## RAM export receipts and restart

Save RAM records the new output directory before source enumeration. Jobs shows
the recorded destination and confirmed file/link count separately from inventory
progress. Each file or link install and its parent flush precede a transaction
that records the raw relative path, content fingerprint and written byte count.
The same transaction updates the job totals. Metadata measurement includes the
logical bytes of these receipts. The registry migration is additive and preserves
versions 1 through 4 and legacy progress fields.

The final filesystem flush precedes a transaction that commits both the export
completion and the session's last saved copy. On startup, an export interrupted
before that checkpoint retains its destination and confirmed writes. If final
publication committed before result delivery, startup restores the job as
complete. Neither the export nor recovery advances the drive writeback timestamp
or changes a common baseline. A new request creates another private output folder.

The subprocess test exits after the first file receipt and after final
publication, without unwinding or delivering a final result. Real service
startup retains the exact destination, contents, coverage and receipt in both
cases. The test passes on ordinary host storage and native FAT32, exFAT and NTFS
export destinations. A public Save RAM request also passes after owned USB
removal, with matching job and session records. Reports are in
`.fitness/evidence/portable-drive-ram-export-receipts/`.

A file placed before its receipt transaction might be present without appearing
in the confirmed total. Recovery preserves the export tree and remains read-only
with respect to its contents. Recovery for unpublished staging in an interrupted
export and broader pressure and responsiveness tests remain open. The full plan's
backup and conflict receipt gates remain open as well.

## Incomplete conflict variant isolation

Conflict recovery reserves the destination names of incomplete variants before
applying scan results. A new conflict reserves its names before creating the
first variant. The reservation for a completed conflict stays in place through
the current pass, whose inventory predates those installs. The next pass can
reconcile the completed names as ordinary files. Names reserved by a different
incomplete conflict are unavailable when picking a new variant name.

The regression stops the copy after its first installation, reopens the registry
and reports a named event for only that new variant. The prior revision copied
it as an ordinary file. With the guard, the event writes nothing, the subsequent
full scan finishes the same conflict while retaining the earlier installation,
and later ordinary edits to a completed variant still propagate. The host and
native tests exercise names that sort both before and after the original. The
negative control and FAT32, exFAT and NTFS reports are in
`.fitness/evidence/portable-drive-conflict-recovery/`.

## Conflict copy provenance and job receipts

Each flushed variant file or link now records its conflict ID, source side,
destination side, lossless relative output path, content fingerprint and
written byte count. A job updates its conflict-copy counts in the same
transaction. Automatic sync retains provenance even without a job ID. Inventory
progress and common baseline writes remain independent. Metadata measurement
accounts for the receipt rows as operational data.

A stopped preservation pass leaves one installed variant and one receipt.
After actual service startup marks the old operation interrupted, a named
variant-only event writes nothing. Full retry verifies the first version in
place and installs three more copies under the same conflict ID. The first job
keeps one receipt and the retry gets three. The test verifies all four recorded
sides, paths, payload hashes and byte counts, and exercises both filename sort
orders on FAT32, exFAT and NTFS. A separate ordinary-storage file/directory
conflict verifies that automatic receipts name the preserved directory child.
Reports are in `.fitness/evidence/portable-drive-conflict-recovery/`.

The 281 enabled backend tests passed. Local backend comparison found zero new
clone groups. The architecture service reduced the existing preserve function
from CCN 26 to 5 by using one entry verification path for standalone files and
directory children. Repository-wide duplication and structural checks remain
open because the architecture service could not initialize both analyzers.

Counts cover committed receipts. A file installed before an interrupted receipt
can survive and be verified on retry without being recounted under the retry's
job. The confirmed-install recovery below now covers that gap when the writer
has saved its flushed-write record. Broader recovery after changes to
incomplete variants and directory mount lifetimes remains open.

## Published backup results and restart

The publication journal carries its owning job ID. The registry transaction
that commits the version and current head now also records the backup version ID,
backup kind, installed path and written byte count on that job. The Jobs panel
shows this result alongside the job's outcome and any partition remount status.
Startup can report a file backup as completed when publication committed before
worker result delivery. A recovered image can report the published artifact
while retaining the recorded interruption or remount outcome.

The restart test covers ordinary file backups and partition images before
result delivery, and injects a failure at the receipt write to verify that
version history, the head and the job receipt recover together. A second test
blocks the final image name and verifies that recovery preserves the existing
file and the prepared image.

The branch was rebased on main at `16e9a71e`. All 283 enabled backend tests
passed, and the daemon, CLI and file-manager targets type-checked against that
revision. The native VM checks passed on FAT32, exFAT and NTFS, including
read-only partition access restoration and Btrfs extent sharing for file and
image backups. Reports are in
`.fitness/evidence/nov27-backup-publication-{native,btrfs}-*/`. Rust formatting
passed for the changed files. The workspace formatter reported three existing
blocks in the file-manager UI inherited from main.

The architecture comparison found no new high-complexity functions and two
additional clone groups. The scoped clone report identifies repeated calls in
existing image and native-filesystem fixtures after the backup job signature
changed. The affected fixtures exercise different recovery and storage behavior.

Item 1.4 remains Partial. The receipt covers the complete published backup.
Per-item coverage and recovery of unpublished work interrupted earlier in
staging remain open.

## File backup staging receipts

The daemon records the staging path and observed inventory coverage in the
operation. Each checked file or link install contributes a raw relative path,
fingerprint and byte count to the local registry after destination flush and
manifest entry commit. The per-path receipt and the job totals commit together.
Directory metadata can still be finalized later, and progress during scanning
stays separate. Startup reports recorded effects without reading the external
backup destination.

A retry creates a separate staging tree. The previous published version stays
current until the new tree and manifest are ready. The publication transaction
replaces staging details with the published result and retires the operation's
staging receipts. Completed per-path metadata stays in that version's manifest.
The indexing exclusion for an explicit destination is recorded before writing
payload files into staging.

An exFAT retry exposed a directory identity change between staging and
publication. The operation links to the private tree by its version ID and
exact path. Publication checks the finalized tree's filesystem identity and
its sealed manifest.

The subprocess fixture exits after the first confirmed file and injects a
receipt failure after a second install. With the destination unavailable,
service startup retains the earlier receipt and the previous current backup.
A new job publishes a separate version. The host test verifies a non-UTF-8
receipt path. All 284 enabled backend tests pass, and the file manager, daemon
and CLI targets type-check. Nine VM invocations pass across FAT32, exFAT and
NTFS, covering this fixture, read-only collection and Btrfs extent sharing.
The VM report is in `.fitness/evidence/nov27-file-backup-staging-final-1795801464/`.
The changed Rust files pass formatting. Backend Clippy passes with the
`chunks_exact_to_as_chunks` lint allowed for the two existing geography call
sites on main.

The architecture comparison keeps clone groups, total dependency cycles and
average and maximum complexity unchanged. The diff review still flags duplicate
spans touching earlier code, with no new high-complexity functions.

An install can reach disk before its receipt transaction. The incomplete tree
can retain that file, and the earlier path and count remain the confirmed
result. Item 1.4 remains Partial pending unpublished image staging recovery and
reconciliation of unreceipted mutations.

## Unpublished partition image recovery

Image jobs register the private output file and destination identities before
reflinking or copying any partition bytes. Preparation atomically transfers
ownership of the verified image to the existing publication journal. A failed
handoff releases the unpublished image and manifest scratch. Source partition
mount state remains on the original job.

Storage maintenance retires an interrupted private image through the existing
identity-checked quarantine path. The journal covers both the original and
quarantine names. Disconnected or changed destinations retain a typed recovery
report. Name replacement or additional links prevent cleanup. Each completed
image and current reference remains pinned to the existing publication history.
The recovery worker has no partition authority calls.

The host fixture exits during copying and at the actual quarantine boundary,
then exercises normal daemon startup. It verifies an offline destination and
reconnect, a foreign replacement, the old image's exact bytes, and a failed
manifest-publication handoff. The 286 enabled backend tests pass. The helper
builds, application targets type-check, and scoped backend Clippy passes with
the inherited geography lint allowed. The VM runs the cleanup, authorized
imaging with read-only mounts and catalog access, and Btrfs extent-sharing
fixtures on FAT32, exFAT and NTFS. All nine invocations pass. At the exFAT
quarantine boundary, a changed parent identity keeps the temporary image and
its exact recovery path. The report is in
`.fitness/evidence/nov27-unpublished-image-final-1795802192/`.

The architecture comparison leaves average and maximum complexity and
duplication unchanged. Factoring the registry handoff and ownership checks
removed the initial hotspots except the new file-retirement function at
CCN 16, which handles both live and restarted ownership and both staged names.
The structural report also flags the extracted existing image collection
steps. Recovery for interrupted changes without receipts remains open under
item 1.4.

## File backup space review

File-backup review reuses the guarded inventory with hashes disabled and an
in-memory SQLite store. The estimate is limited to 4,096 entries, 4 MiB of
accounted inventory metadata and a one-second budget checked between entries.
One estimate can run per service. An unavailable or busy estimate leaves the
normal space and destination review usable. Review writes no inventory rows to
the registry or backup destination. The largest observed file is compared with
the known destination file-size limit. The standalone estimate sums logical file
lengths rounded to the destination allocation unit, counting each path
separately and excluding directory and metadata overhead.

The actual collection uses its full manifest inventory for the FAT32 file-size
check before installing the first payload. Per-file checks still catch length
changes after inventory. The estimate is advisory for Btrfs sharing, compression
and hard links, with normal headroom tested again before execution.

The final backend retry passed all 289 enabled cases with four test threads.
The earlier default-concurrency run had one catalog lease test failure that
did not recur. Source fixtures verify a 10 GiB sparse length without a payload
read, hard-linked names, partial inventory coverage and the absence of stored review
rows. The daemon, CLI and file-manager targets type-check. Backend Clippy
passes with the inherited geography lint allowed. Native tests verify early
FAT32 rejection, file-backup version and timestamp behavior on FAT32, exFAT
and NTFS, and Btrfs file/image extent sharing. The VM report is in
`.fitness/evidence/nov27-file-backup-space-final-1795802885/`.

The private compositor captured the estimate and visible Start and Cancel
controls in both appearances. The light run also published a backup through
the dialog. The broader runner failed later when trying to reopen the drive
context menu, so this evidence covers the file estimate and publication
steps. Reports and screenshots are in `/tmp/lsc-space-dark.ScybTw/run/` and
`/tmp/lsc-space-light.pLmqZ9/run/`. The full current UI acceptance remains
open under item 7.5.

The architectural comparison kept clone groups, dependency cycles and average
and maximum complexity unchanged. The diff review still flags duplicates
touching existing code and found no new high-complexity function.

## Btrfs backup review and reflink failure

Review and preparation check effective write access to an existing partition
bucket. File backups also check the Btrfs tool and verify that any selected
base is the recorded read-only subvolume. Image backups verify the recorded
image revision. Each destination has its own version history. Review creates
no files or directories. The collector uses the verified base through a held
descriptor. A refused file reflink stops the backup before writing its payload
and keeps previous versions available.

The 290 enabled backend tests pass. Daemon, CLI and file-manager targets
type-check. Backend Clippy passes with the inherited geography lint allowed.
The Btrfs guest passed six top-level tests on each of FAT32, exFAT and NTFS.
The suite covers sharing in file and image backups, hard-link groups, base
identity and destination changes, missing tooling, effective bucket permission
and unprivileged retention. The report is in
`.fitness/evidence/nov27-btrfs-capability-matrix-1795804200/`.

Clone groups, dependency cycles and average and maximum complexity remain
unchanged. The comparison matched two existing `install` functions in the
sync module and reported a complexity increase. Lizard reports the same two
values before and after the change. At this checkpoint, late destination
failures and final target verification still needed coverage.

## Destination file verification before backup publication

Newly installed regular files are read back from the private version before a
file receipt is recorded. The retained output descriptor must still identify
the installed file. The collector compares its SHA-256 fingerprint with the
captured source, reading in bounded blocks and checking for cancellation.
Btrfs delta writes still compare and replace only changed ranges.

The host fixture modifies the actual staging descriptor during a regular copy.
The native fixtures modify a reflinked byte in an otherwise unchanged range.
The mismatch stops the job and leaves the previous version and both current
references intact. Retrying with the same source produces exact bytes. On
each native source format, `btrfs filesystem du --raw` measures 256 KiB of
exclusive data for a 4 KiB edit in the 2 MiB file. Old data remains exact after
retry. The same guest run covers successful copies, timestamp and metadata
behavior, and bounded retries on FAT32, exFAT and NTFS. All fifteen invocations
pass. The report is in
`.fitness/evidence/nov27-verified-reflink-allocation-1795804787/`.

The 291 enabled backend tests pass with the packaged RAM helper. Daemon, CLI
and file-manager targets type-check, and backend Clippy passes with the
inherited geography lint allowed. At this checkpoint, late allocation and
quota failures still needed coverage. Full UI acceptance remains open under 7.5.

Duplication, clone and dependency-cycle counts, and average and maximum
complexity remain unchanged. The diff reports the new verification branch
in `Root::copy` and matches two existing sync functions named `install`.
Direct Lizard measurements give those sync functions the same complexity
values before and after the change.

## Btrfs capacity loss after backup review

The service accepts a reviewed backup while the destination still meets its
space requirement. At the first flushed copy chunk, the test either limits
the new snapshot's qgroup or reserves extents until the disposable Btrfs
volume is full. The worker reports the corresponding kernel error through
the normal job result. The registry and on-disk current reference still name
the byte-exact previous version. The failed staging record has zero confirmed
files and there is no pending publication. Clearing the capacity restriction
and reviewing again produces an exact new version.

A guest debugger caught `SIGBUS` in SQLite's closing WAL checkpoint before
the fix. The unpublished manifest now opens in exclusive mode before enabling
WAL, so SQLite keeps its index in memory during collection and failure
cleanup. Successful publication still seals the same standalone, checksummed
manifest. [SQLite write-ahead logging](https://www.sqlite.org/wal.html#use_of_wal_without_shared_memory)

The debugger log is in
`.fitness/evidence/nov27-btrfs-capacity-debug-1795805096/`. The final guest
run passed eight top-level cases on each of FAT32, exFAT and NTFS, including
both capacity-loss cases. See
`.fitness/evidence/nov27-btrfs-late-capacity-exclusive-1795805178/`.
Six additional guest cases passed for authorized image publication and
Btrfs file and image sharing across the three filesystem fixtures. See
`.fitness/evidence/nov27-btrfs-exclusive-manifest-images-1795805211/`.
All 291 enabled backend tests passed. Daemon, CLI and file-manager targets
type-check, and scoped backend Clippy passes with the existing geography
lint allowed.

Average and maximum complexity, clone groups and dependency-cycle counts
remain unchanged. The comparison flagged a clone touching the store and
reported the same unchanged script cycles as both added and removed.

## Private compositor drive menu and offline RAM browsing

The prior menu timeout reproduced with the current application and daemon.
Keeping the input pointer in place while the context menu opens let the
runner verify the rendered menu after cancellation and after completion.
The image-action click now follows the rendered row, and the offline RAM
check returns the Mounts list to the RAM row after working with the drive
menu. It opens the offline row and verifies the displayed RAM address and
file listing. The address check reads the field through Files' copy shortcut
on the private clipboard, preserving exact case and spaces.

The focused dark backup review passed lazy directory selection, cancellation
of read-only collection, file publication and image review. The focused dark
RAM run opened a disconnected RAM view, exported its edits, and confirmed
writeback after reconnect. It removed the source while its folder was open
and verified the RAM copy after the error changed the Mounts layout.
The light catalog-redaction run also passed.
The reports and screenshots are in `/tmp/lsc-uip-image.cNVP7O/run/`,
`/tmp/lsc-uip-dark-ram-detach.ZE2wQB/run/` and
`/tmp/lsc-uip-redaction.nV3Vil/run/`. Both isolated CLI admission tests
passed with the rebuilt binaries.

The full dark and light runs each recorded 56 observations. Both exercised
folder enrollment, file backup, image review, the offline RAM view,
backup-backed FUSE catalog reads, exclusion navigation and the conflict
notice and Jobs view. Both verified the exact portable and local variant
contents on each side. Reports are in `/tmp/lsc-uip-dark-exact.g9g3uz/run/`
and `/tmp/lsc-uip-light-exact.bKpaBv/run/`. The final image selector located
the rendered action in both screenshots and passed the live filesystem-UUID
fallback run in `/tmp/lsc-uip-identity-final.8U1uLR/run/`, including exact
backup-directory browsing after daemon restart.

Clone and dependency-cycle counts and average and maximum complexity are
unchanged. The integrated test adds two complexity points for verifying a
RAM-specific conflict and checking both copies.

## Live policy editor name equivalence

The old rule lookup returned no override for an alternate spelling that FAT32
and exFAT resolved to a folder with two saved exclusions. Default NTFS3 kept the
spellings distinct. The control is in
`.fitness/evidence/nov27-rule-alias-control-1795823731/`.

The editor and CLI now use guarded metadata to recognize equivalent directory
spellings. The reply keeps the requested address and combines both flags across
matching records, retaining each exclusion until an explicit save. A save uses
the observed folder name, atomically retires equivalent older rules and records
catalog cleanup intent when requested. The coordinator rechecks the relevant
local rules in a write transaction before committing. The host regression pauses an accepted
edit, changes those rules, and verifies refusal and a successful fresh edit.
Offline and nonexistent-folder operations still use their literal addresses.

The final guest runs passed five cases on each of FAT32, exFAT, default NTFS3,
and NTFS3 with `nocase`. The tests cover live rule reads, rollback and retry,
distinct directory names, future exclusions, bind aliases and historical
redaction. Reports are in
`.fitness/evidence/nov27-policy-live-final-default-1795824136/` and
`.fitness/evidence/nov27-policy-live-final-nocase-1795824136/`.

All 292 enabled backend tests passed on the two-thread retry. An earlier
four-thread run hit a SQLite lock in the partition preparation test. Daemon,
CLI and file-manager targets type-check. Scoped backend Clippy passes with
the inherited geography lint allowed. Clone groups, dependency cycles,
and average and maximum complexity remain unchanged. The diff report still
flags existing clones touching the service.

The focused editor passed in both appearances with a rebuilt fixture daemon.
Each run retained both flags when saving old rules outside the recent status
page. Reports are in `/tmp/lsc-policy-final-dark.o5GEBr/run/` and
`/tmp/lsc-policy-final-light.TCmA0a/run/`.

## File fingerprints for exFAT image reads

The native control reproduced ESTALE on exFAT when the image mount
reported whole seconds and the original file had a fractional modification
time. The FAT32 and NTFS3 controls opened normally. The control report is in
`.fitness/evidence/nov27-image-rounding-control-1795824585/`.

A rounded exFAT FUSE image file now opens when its size and whole-second
timestamp match and its retained descriptor yields the expected SHA-256.
The catalog can use its saved digest or find one in a completed, checksummed
file-backup manifest for the same original directory and file revision.
That lookup observes the catalog's byte and time limits, even if only the
manifest is still available. The existing exact-timestamp and provider
lifetime checks cover other reads. The backup and catalog formats are unchanged.

The proof guest opens the image with the sibling file tree offline. It
then verifies ESTALE for a manifest checksum mismatch, a same-size rewrite
at the same modification time, and a fractional entry without a digest.
The proof and existing image authority, read-only, and lifecycle tests run
on native FAT32, exFAT, and NTFS3. Reports are in
`.fitness/evidence/nov27-image-precision-commit-proof-1795824991/` and
`.fitness/evidence/nov27-image-precision-commit-lifecycle-1795824991/`.

All 292 enabled backend tests pass. The daemon, CLI, and file-manager targets
type-check, with an existing future-incompatibility warning from
`proc-macro-error2`. Backend Clippy passes with the inherited geography lint
allowed. Formatting and whitespace checks pass.

The architecture comparison found no new clone groups or complexity hotspots.
The reported cycle additions and removals list the same members in a different
order, all in unchanged Python files. The cycle count and average and maximum
complexity are unchanged.

## USB removal during ordinary folder sync

The disposable guest now runs its own udev listener. Before enrollment, its
normal lsblk inventory must report the same filesystem UUID as the owned
device probe. The ordinary folder test uses the production discovery callback.
The existing RAM removal test shares the same USB checkpoint helpers and
passed on exFAT with the updated fixture.

Each filesystem confirmed one durable file installation, then removed the
emulated USB frontend after 1 MiB of an 8 MiB replacement reached staging.
The accepted sync returned native EIO and recorded exactly one completed
installation. The original portable file and full local edit survived.
Deletion propagation was enabled, and the disconnected drive did not cause
the paired folder to lose an untouched file.

The daemon restarted while the drive was absent. Remounting the returned
device, with its original UUID and a new disk sequence, triggered automatic
sync without a file manager or explicit Sync request. The daemon retained
the failed operation's original receipt, removed the staging file, copied
the complete local replacement and offline addition, and preserved one
conflict with both versions on both sides. The two edits had the same size
and modification times as their respective baseline files.

Both USB controls completed in each of the FAT32, exFAT, and NTFS3 reports
under `.fitness/evidence/nov27-usb-sync-gate-*-1795825444/`. This covers
transport removal during a write. Separate power-loss and broader deletion
interruption cases remain open.

Average and maximum complexity, clone counts, and cycle counts are unchanged.
The architecture comparison flags existing clones in the service file, which
adds only a test module declaration, and reordered cycles in untouched scripts.

## Preferred conflict filenames

The USB test first reproduced the difference between the planned
`report.portable.txt` and `report.local.txt` and the generated names that
always carried a hash. New conflicts use the short names when both folders
have those names available. A collision uses the existing hash and numbered
fallback sequence. Existing records continue to supply their stored names.

Ordinary USB reconnect verified the short filenames and both variants'
contents on FAT32, exFAT, and NTFS3. The separate native collision matrix
preserved an existing preferred name with identical contents and a different
file at the first hash-suffixed name, selected the numbered fallback, and
kept one conflict after another scan. Evidence is in
`.fitness/evidence/nov27-usb-sync-names-*-1795825630/` and
`.fitness/evidence/nov27-conflict-name-collisions-1795825630/`.
The exFAT USB scenario also passed on CachyOS 7.3.6 at
`.fitness/evidence/nov27-usb-sync-current-exfat-1795825842/`.

All 292 enabled backend tests passed. The daemon, CLI and file-manager targets
type-check, and backend Clippy passes with the inherited geography lint allowed.
The 13 USB controller and VM-runner tests passed.
The architecture comparison found no new clone groups or complexity hotspots.
Its reported clone locations match existing baseline entries, and newly listed
cycles contain the same members as removed entries in unchanged scripts.

The full private Files workflow passed 56 observations in each appearance
with the rebuilt fixture daemon and existing Files binary. Both runs
verified exact portable and local variant contents, the conflict notice,
and the Jobs view. The first attempts lacked English OCR data. The completed
runs used a verified temporary copy and did not change system configuration.
Reports are in `/tmp/lsc-nov27-conflict-final-dark.HS9NRZ/run/` and
`/tmp/lsc-nov27-conflict-final-light.hlZU4g/run/`.

## Userspace NTFS and colon filenames

The installed ntfs-3g 2026.9.28 reports the same `fuseblk` type for its
default and Windows stream interfaces. Both provide the NTFS attribute
word. The Windows interface additionally answers the `ntfs.streams.list`
size query, including for an empty list. The default interface returns
`EOPNOTSUPP` for that query. These observations come from
`.fitness/evidence/nov27-ntfs3g-options-*-1795826164/`.

The control admitted a Windows stream address as a missing ordinary file.
The guard now checks only colon-bearing paths on the retained FUSE volume
descriptor. It preserves literal colon names when the default interface is
verified and refuses a stream address or an ambiguous interface before any
copy or directory creation. The guarded test checks both original files
and literal directory entries. [NTFS-3G manual](https://github.com/tuxera/ntfs-3g/wiki/Manual#alternate-data-streams-ads)

Seven cases passed on each ntfs-3g profile and on native FAT32, exFAT and
NTFS3. They cover union, conflicts, deletions, versioned file backups,
catalog exclusions, case and filename handling. Results are under
`.fitness/evidence/nov27-ntfs3g-{default,windows,kernels}-1795826347/`.
Separate real GPT tests passed live catalog reads and backup fallback,
temporary read-only collection and restoration, and authorized imaging.
The Btrfs destination image run also passed. Reports are under
`.fitness/evidence/nov27-ntfs3g-{authority-final,image-final}-1795826492/`
and `.fitness/evidence/nov27-ntfs3g-btrfs-image-1795826389/`.

The ordinary RAM copy and writeback passed on ntfs-3g at
`.fitness/evidence/nov27-ntfs3g-ram-ready-1795826492/`. A separate full
source test preserved the portable original and RAM edit at ENOSPC but
found an extra staging entry. The read-only writeback fixture's in-place
remount is unsupported by fuseblk. The original results are in
`.fitness/evidence/nov27-ntfs3g-ram-1795826389/`. The next checkpoints cover
the staging fix and the verified mount-level read-only test.

All 292 enabled backend tests passed. The daemon, CLI and file manager
type-check. Backend Clippy passes with the inherited geography lint
allowed. The architecture check found the same clone groups, cycle count
and average/maximum complexity. Its flags match baseline clone fragments
and reordered cycle members in unchanged scripts.

## Full userspace NTFS writeback and staging lifetime

The disposable ntfs-3g trace recorded ENOSPC first on the staging write and
again on an unlink issued while the staging descriptor remained open.
After the open handles retired, the same name could be deleted without
freeing space elsewhere. The control is in
`.fitness/evidence/nov27-ntfs3g-ram-stage-trace-1795826574/guest.log`.

The shared drive copy stage closes its open handles before unlinking
an unpublished name. Receipt readback borrows a copy of the descriptor
for the streaming call, which closes that handle before temporary path
cleanup. The same ordering applies to failed atomic
installation. Staging proofs for detached media and successful durable
write receipts continue to use the existing local registry.

The full-volume writeback gate passed on ntfs-3g, FAT32, exFAT and NTFS3.
It verified that both an explicit flush and eject preflush report ENOSPC,
keep the original portable file and complete RAM edit, and retire staging.
Flushing and ejecting succeed after space returns. Reports are under
`.fitness/evidence/nov27-ntfs3g-stage-order-{full,kernel}-1795826698/`.
An actual USB return after a partial ordinary exFAT write and a second
removal during NTFS3 RAM staging cleanup both passed. Reports are under
`.fitness/evidence/nov27-usb-sync-stage-order-{ordinary,ram}-1795826729/`.
The Btrfs checks for retained versions, shared extents, and corrupted output
also passed at `.fitness/evidence/nov27-ntfs3g-stage-order-btrfs-1795826751/`.

All 292 enabled backend tests passed. The affected application targets
type-check and backend Clippy passes with the inherited geography lint allowed.
The architecture report flags the existing root test clone and reordered
cycles in unchanged scripts. Clone and cycle totals remain unchanged.

## Read-only userspace NTFS writeback

A guest probe verified that a VFS-only read-only transition refuses actual
writes on the ntfs-3g mount even though its backing filesystem stays writable.
The inverse transition restored write access on the same mount. The probe
is at `.fitness/evidence/nov27-ntfs3g-readonly-mount-method-1795826818/`.

The RAM writeback fixture now uses those mount flags for ntfs-3g and
retains the existing superblock transitions on the kernel drivers. On
both ntfs-3g profiles, explicit flush and eject preflush returned EROFS,
preserved the original portable file and complete RAM edit, and kept its
pending work. Once write access returned, flushing and paused eject passed.
The FAT32, exFAT and NTFS3 runs also passed read-only writeback and the
separate requirement for a verified read-only backing filesystem during
read-only backup collection. Reports are at
`.fitness/evidence/nov27-ntfs3g-rw-recovery-*-1795826955/`.

The final 292 enabled backend tests passed. Scoped Clippy uses the
inherited geography lint allowance. The architecture comparison reports
baseline test clones and reordered cycles, with unchanged clone, cycle,
and average complexity totals.

## Remount discovery and inventory recovery

The native guest held discovery across a lazy unmount and remount of the
same owned GPT partition. All reported drive fields stayed equal. The
kernel's unique mount identity changed. With file notifications disabled
and the ordinary comparison interval set to an hour, the old build missed
the remount on FAT32, exFAT and NTFS3. The control is at
`.fitness/evidence/nov27-mount-refresh-red-1795827261/`.

The retained status worker now compares mounted roots as well as drive
records. It observes the unique kernel mount ID when available, with
ordinary mount identity as a compatibility fallback. This stays local
to the current owner and does not supply execution authorization. A
change retires cached synchronization roots through the existing epoch
and queues a fresh comparison. The worker drops its observation pins
before delivery.

Both sides' pending files converged automatically after the remount on
all three filesystems. The same test then injected an inventory read
failure with the media still mounted. Deletion propagation stayed
enabled. The daemon reported the failure, retained the common file,
and copied the edits on both sides after the inventory recovered.
No Sync request was sent after enrollment. Native relocation and cloned
identity checks also passed in the same guests. Reports are at
`.fitness/evidence/nov27-mount-refresh-green-1795827387/`.

Real inotify overflow/recovery and real image/catalog authority checks
also passed on all three formats at
`.fitness/evidence/nov27-mount-refresh-{events,authority}-1795827456/`.
Application targets type-check and scoped Clippy passes with the
inherited geography lint allowed. The host suite hit the previously
observed SQLite lock in the concurrent partition-preparation test.
The isolated retry passed. Architecture flags list reordered cycle
members in unchanged scripts, with no new clone groups or complexity
hotspots.

## SQLite writer reservation during reconciliation

A regression test forces another connection to write after the completion
transaction reads the pair. With deferred admission, publishing the
completion failed with `SQLITE_BUSY_SNAPSHOT` (517). The control is in
`/tmp/lsc-nov27-sync-writer-red.log`.

Debugger runs of the separate concurrent eject test located two more
read-to-write upgrades. Initial enrollment could fail while updating
the sync-stage journal version after a conditional table creation.
A background sync could fail when updating fingerprint rows after reading
the saved generation. The stacks are in
`/tmp/lsc-nov27-sync-writer-enrollment-gdb.log`.

All three paths now reserve the SQLite writer before reading within
their transaction. Fingerprint publication still compares the recorded
generation under that reservation. Source mount inspection happens before
the writer is reserved, and file staging starts after its reservation
transaction commits. Operation and receipt formats are unchanged.

The concurrent eject test passed 15 consecutive runs under the same
debugger breakpoints without a SQLite error. The deterministic completion
test also passed. Exact replay is recorded in
`/tmp/lsc-nov27-sync-writer-complete-gdb.log`. Native same-path remount
and inventory recovery passed on FAT32, exFAT and NTFS3. The exFAT USB
cancellation test also preserved the completed preflush receipt and later
reconciled successfully. The final guest reports are in
`.fitness/evidence/nov27-mount-refresh-commit-exact-1795828165/`
and `.fitness/evidence/nov27-usb-sync-completion-writer-exact-1795828165/`.

All 293 enabled backend tests passed on the committed sources. Application
targets type-check and scoped Clippy passes with the inherited geography
lint allowed. The architecture report flags pre-existing service-file
clones and reordered script cycles. Clone, cycle and average complexity
totals are unchanged.

## USB removal during authorized partition imaging

An isolated guest ran the production UDisks/PolicyKit image path against an
owned GPT USB partition formatted as FAT32, exFAT or NTFS3. A test checkpoint
held the accepted copy after 1 MiB of source reads and confirmed that the
staged boot sector contained data. QMP removed and reinserted the disk before
the worker resumed. Guest discovery found the same partition and filesystem
UUIDs with a different disk sequence.

In all three guests, the old descriptor returned EIO. The operation kept its
separate restoration failure, left the returned partition unmounted, removed
the staging file and cleared its recovery record. The previous image and
manifest kept their checksums, and the current reference kept its exact bytes.
After an explicit mount and a fresh authorized request, the updated image
became current, the earlier image remained available, and the interrupted job
kept its original result. The unpartitioned exFAT ordinary-sync test also
passed with the updated guest script.

Guest logs and QMP action results are under
`.fitness/evidence/nov27-image-usb-*-20261128011900/`. This checkpoint
covers removal during the copy pass to a non-Btrfs destination.

All 293 enabled backend tests passed. The daemon, CLI and file manager
targets type-check. Scoped Clippy passes with the existing geography lint
allowed. The architecture comparison flagged an unchanged backup test
clone and reordered cycles whose members all match the baseline.

## Interrupted sync deletion before unlink

An opted-in sync deletion moves the target to a private quarantine name
before verifying it for unlink. A killed worker could previously leave that
name in the tree without a recovery record. A fresh comparison could then
copy the internal name to the other side. The negative control is in
`/tmp/lsc-nov27-delete-quarantine-red.log`.

The existing local sync staging journal now records the original address,
enrolled side and fingerprint before the move. An interrupted deletion
rolls back to the original name before a fresh comparison. Restoration
checks the candidate type and bytes, retains its parent through installation
and uses an atomic no-overwrite rename. A changed quarantine or an occupied
original name stops comparison and identifies the path for review. The
recovery record occupies the existing v4 journal. Older readers treat it
as unverified staging and refuse to delete its candidate.

The crash fixture kills a child after it durably quarantines the second
file, reopens the registry, disables deletion propagation and retries.
Both sides receive the original payload, neither receives the quarantine
name, and the first deletion's receipt remains the only confirmed deletion
in the interrupted operation. It passed in both directions on host storage
and on FAT32, exFAT and NTFS3. Separate host tests cover changed scratch
bytes, an occupied original name, a broken symlink restored as a link,
and a refused journal write before any rename.

Disposable native filesystem report:
`.fitness/evidence/nov27-delete-quarantine-20261128013027/report.json`. This
checkpoint covers recovery before the fresh scan. Simultaneous loss of
watch coverage and cancellation during deletion remain open.

The optional ntfs-3g run failed before the drive-side quarantine. Its
syscall trace shows that this mount returns EINVAL for the existing
RENAME_NOREPLACE operation. The file is untouched at that boundary.
The trace is in `.fitness/evidence/nov27-delete-quarantine-ntfs3g-trace-20261128013027/guest.log`.
The FAT32, exFAT and kernel NTFS3 fixture runs all pass.

All 297 enabled backend tests passed. The affected application targets
type-check and scoped Clippy passes with the inherited geography lint
allowed. The architecture comparison's clone and cycle flags match the
baseline, with unchanged counts and average/maximum complexity.

## Newer kernel NTFS driver

The CachyOS 7.3.6 guest mounts the new kernel driver as `ntfs`. `ntfs3`
and the userspace `ntfs-3g` driver remain separate test profiles. The
guest verifies the actual mounted filesystem. The original native run
passed sync, crash recovery and backups, but exposed an unclassified
driver in catalog precision. A disposable mount truncated a requested
123456789 ns timestamp to 123456700 ns and reported the same value after
unmount/remount. Catalogs now record 100 ns storage precision for this
driver and still save the original observed modification time.

In the default kernel mount, the colon-bearing path appears as an ordinary
directory entry and survives synchronization with its literal name. A
version of the kernel that exposes `streams_interface=windows` instead
uses that syntax for named streams. The root guard reads the documented
option from the currently pinned mount's live superblock record and refuses
stream addresses before content access. The options are read from the
live mount table. Parser and guard tests cover absent, literal, Windows and
unrecognized modes. The installed kernel rejects the Windows-mode mount
option, so the new kernel's Windows stream behavior has parser coverage
and an opt-in native fixture. [Linux NTFS driver documentation](https://docs.kernel.org/next/filesystems/ntfs.html)

Both ntfs-3g profiles preserve the original file when the driver refuses
the atomic no-overwrite move needed for a drive-side deletion. They now
report that failure explicitly. The regular kernel drivers completed the
deletion in the equivalent regression test.

The final kernel `ntfs` matrix passed union/conflict handling, deletion,
interrupted deletion recovery, file versions, catalog exclusion and
precision, case collisions, literal colons and unsupported names. The
native read-only and full-media RAM tests passed as well. The
FAT32, exFAT and NTFS3 cases and both ntfs-3g profiles also passed their
respective regression tests.

The Btrfs allocation test on the new kernel preserved the previous file and
image versions. A 4 KiB image edit used 256 KiB of exclusive allocation.

The final guest reports are in
`.fitness/evidence/nov27-kernel-ntfs-*-20261128013919/`. The literal filename
probe is in `.fitness/evidence/nov27-kernel-ntfs-probe-default-20261128013452/`.
The precision probe is in `.fitness/evidence/nov27-kernel-ntfs-time-20261128013617/`.
The unsupported option is recorded in
`.fitness/evidence/nov27-kernel-ntfs-probe-windows-20261128013430/`.

Authorized partition imaging, read-only image browsing and remount passed
with the rebuilt catalog helper. Guest UDisks restored the source with
its default NTFS3 driver after imaging a source mounted with the newer
kernel NTFS driver. Preserving the original driver and options remains
a separate restoration check.

All 298 enabled drive tests and four core mount-inventory tests passed.
The daemon, CLI and file manager targets type-check. Scoped Clippy passes
with the existing geography lint allowed. The architecture report's
clone and reordered cycle findings match the baseline.

## Source mount driver and pathname options after backup

Explicit `udisksctl mount --filesystem-type ntfs` still selected
the installed ntfs-3g helper in the kernel NTFS guest. The disposable probes
are under `.fitness/evidence/nov27-restore-mount-probe-*-20261128014551/`.
The daemon now captures the mounted view immediately before its authorized
unmount. It binds that view to the selected block device and requests the
driver and supported pathname choices through the existing UDisks action.
Restoration checks the actual driver, filesystem subtree, known options and
access mode. A substitution produces a separate restoration warning and
leaves the verified image available.

On FAT32, NTFS3 with `nocase`, and default ntfs-3g, the checks confirmed
the original driver and preserved payload access. The ntfs-3g Windows
profile preserved an existing named stream with an explicit allow rule in
the private guest's UDisks configuration. Kernel exFAT and kernel NTFS
fixtures used installed FUSE helpers instead. Both showed the completed
image and typed restoration warning. Temporary read-only collections
verified the same filesystem subtree and pathname options before reading.
FAT32, exFAT, NTFS3 and kernel NTFS read-only tests passed, including
cancellation or a retained completed backup after late cancellation.

The exFAT USB interruption fixture still refused to restore the returned
device from the expired image job, preserved the earlier backup and
allowed a fresh image. Evidence is under
`.fitness/evidence/nov27-restore-mount-*-20261128015711/`. General mount
options are still controlled by UDisks policy and the installed helpers.

All 298 enabled backend tests passed. The daemon, CLI and file manager
targets type-check. Scoped Clippy passes with the inherited geography
lint allowed. The architecture comparison flags baseline clones and
reordered members of existing script cycles.

## Btrfs source subvolume during backup

A private UDisks fixture created two subvolumes on one Btrfs partition
and made the alternate tree the default. With the original mount of
`/selected,portable`, both subvolumes contained `view.txt` with different
bytes. The control completed imaging and then mounted the alternate tree.
It recorded a restoration warning. The guest log is under
`.fitness/evidence/nov27-btrfs-source-view-red-20261128020128/`.

The daemon now reads the numeric subvolume ID from the kernel record of
the pinned original mount. It supplies that ID to UDisks for restoration
and temporary read-only collection. It verifies the ID and filesystem
root on the resulting mount. The subvolume name is used only as an
observed path, including its comma. [Btrfs mount options](https://btrfs.readthedocs.io/en/latest/ch-mount-options.html)

On CachyOS 6.18.65 and 7.3.6, imaging and read-only file collection both
restored the selected writable view. The file backup contained the
selected tree's bytes. The regression also verified the completed image's
SHA-256 and the live file bytes after each remount. FAT32, exFAT and
NTFS3 restoration checks passed. Reports are under
`.fitness/evidence/nov27-btrfs-source-view-*-20261128020228/`.

All 298 enabled backend tests passed. The daemon, CLI and file manager
targets type-check. Scoped Clippy passes with the inherited geography
lint allowed. The architecture comparison's cycle flags match existing
cycle members in the baseline.

## Persistent source identity for Btrfs sync pairs

Two subvolumes shared one Btrfs partition. The selected mount and the
default mount both contained `view.txt` with different contents. With a
legacy drive-only pair the disposable control restarted on the alternate
mount and copied queued data into it. The red fixture is in
`.fitness/evidence/nov27-btrfs-pair-red-20261128020800/guest.log`.

New Btrfs folder and RAM enrollments save the selected directory identity
before reconciliation. Linux's Btrfs filesystem ID includes the subvolume
ID. The same storage record also retains inode and available birth time
for selected directories within that subvolume. Preparation checks the
saved identity before admitting a writer. The data is held in the local
registry. [Linux Btrfs statfs](https://github.com/torvalds/linux/blob/v6.18/fs/btrfs/super.c#L1827-L1835)

Older records can acquire the binding when a previously published portable
scan contains matching drive, subtree and persistent root evidence.
The absence of a binding still uses the legacy drive-level validation.
The migration fixture removed only the new field, preserved the actual
scan record, rejected the alternate mount, and saved the recovered
identity when the original tree returned.

The native folder and RAM tests stopped the daemon, attached the alternate
view, and confirmed its bytes stayed intact while the local view remained
editable. After restart with the enrolled tree mounted at a new path,
automatic reconciliation copied the retained edit to that tree. The
legacy migration test and FAT32, exFAT and NTFS3 reconnect and cloned
identity controls passed. The Btrfs destination controls confirmed
immutable earlier versions and shared allocation. Reports from all five
runs are under `.fitness/evidence/nov27-btrfs-pair-*-20261128021606/`.

The core tests also caught a no-index policy round-trip difference
introduced by the live mount-option field. Saved no-index scopes now
omit live options and retain the mount table signature used for
freshness validation. The fix is in commit `25ce558b`.

All 298 enabled drive backend tests passed. The daemon, CLI and file
manager targets type-check. Scoped Clippy passed with the inherited
geography lint allowed. The architecture comparison showed the same
cycle sets, duplication count and average complexity as the baseline.


## Interrupted sync receipts on Btrfs source views

An owned native fixture enrolled one Btrfs tree and left a partial copy and
prefix proof through the real sync staging path. After restart on the
alternate subvolume, a second enrollment previously retired that receipt
while the partial data remained on the original tree. The reproduction is in
`.fitness/evidence/nov28-sync-staging-red-authority/guest.log`.

New portable receipts include the Btrfs filesystem ID as exact unsigned
digits. The named-change scheduler skips receipts for other subvolumes
and local receipts for other pairs. Recovery still verifies the content of
a found stage before removing it or restoring a deletion quarantine.
For a legacy Btrfs receipt, a missing candidate only supports retirement
through the original pair with a confirmed source binding. A legacy pair
without that evidence retains an absent receipt until the original view can
be established or the staged data can be verified. The local database moves
to version 5 when it first writes a scoped receipt so an older daemon cannot
recover the receipt with partition-only matching.

The native Btrfs runs cover new and legacy receipts across a daemon restart,
recovery after a mount-path change, and RAM writeback to the enrolled view.
FAT32, exFAT and NTFS3 each pass native sync across an acknowledged emulated
USB unplug and replug. Reports are under
`.fitness/evidence/nov28-sync-staging-commit-*/`.
The rebuilt FUSE helper mounts and reads a catalog using the version-5
registry and rejects a replaced backing payload for an existing open file.

All 299 enabled backend tests passed. The daemon, CLI and file manager
targets type-check, and scoped Clippy passed with the inherited geography
lint allowed. The architecture reports contain identical clone signatures
and cycle memberships. The two sync entry points each add one fallible
check to establish which Btrfs view can own a recovery record.


## Recovery of interrupted symbolic-link replacements

A child process stopped at the actual write boundary after staging a
replacement symlink. The old implementation copied the abandoned temporary
directory into the local mirror when it restarted. The reproducible failure
is in `/tmp/lsc-nov28-link-staging-red-full.log`.

Sync replacements now reserve a journaled staging name before creating the
link. The recovery pass checks the staged type and exact link-target
fingerprint, then uses the existing checked deletion path. New links use an
exclusive direct creation at the final name. The replacement compares link
bytes through held descriptors and rechecks the destination parent before
the final rename. Older unjournaled temporary names have no ownership
evidence and remain ordinary entries. Changed candidates and stages with
unacknowledged creation are kept for review.

The restart fixture passed with its working tree and registry on native
Btrfs and kernel NTFS. Btrfs tests also confirmed that an alternate
subvolume leaves another pair's receipt intact. Native FAT32, exFAT
and NTFS3 passed the versioned file-backup controls. Reports are under
`.fitness/evidence/nov28-interrupted-link-commit-*/`. All 301 enabled
backend tests passed. The daemon, CLI and file manager targets type-check.
Scoped Clippy passed with the inherited geography lint allowed.


## Automatic sync through a secondary Btrfs mount

The native control held the advertised mount on a different subvolume
and returned the enrolled tree at another path. The old daemon left the
queued edit local for the entire twelve-second observation. The repro
is in `.fitness/evidence/nov28-secondary-btrfs-view-red/guest.log`.

The status worker now observes secondary Btrfs mount records for the
same block device. Changes schedule reconciliation even when the
advertised drive row remains the same. Preparation matches a candidate
against the observed mount and the enrolled directory's persistent
identity. The worker retains the verified root through reconciliation.
The block-device read-only observation stays separate from per-view
flags. Candidate selection prefers a writable matching route and retains
the advertised route when it ties.

The native subfolder controls created the same relative path on both
subvolumes. With the default view advertised throughout, the queued
edit reached the enrolled subfolder after the next status refresh.
The same passed with a read-only primary mount. Native legacy migration,
RAM reconnect, and Btrfs image restoration passed. The FAT32, exFAT and
NTFS3 reconnect and clone controls also passed. Reports are under
`.fitness/evidence/nov28-secondary-btrfs-view-*/`.

All 302 enabled drive-backend tests passed. The daemon, CLI and file
manager targets type-check.
All 624 enabled core tests passed with the packaged media worker. Scoped
Clippy passed with the inherited geography lint allowed. Architecture
reports contain the same clone signatures and dependency-cycle memberships.

## Occupied conflict fallback names

The conflict fixture occupied the preferred name and two numbered candidates.
The suffixed candidates contained the same bytes as the portable edit. The
previous daemon treated the first file as its conflict output. The red fixture
is in `/tmp/lsc-nov28-occupied-conflict-red.log`.

The allocator now checks name availability on both roots for every new
conflict. Existing conflict records still drive retries. Name allocation
uses metadata and skips the content reads previously used to compare
occupied candidates. The native FAT32, exFAT and NTFS3 runs verify numbered
fallback, retained originals and ordinary files, and retry of an incomplete
conflict under its existing names.
Reports are in `.fitness/evidence/nov28-conflict-unoccupied-variants-commit/`.
Scoped Clippy passed with the inherited geography lint allowed.

## Directory-conflict inventory cleanup

A failed conflict registration previously left a temporary directory
inventory in the drive registry. Startup also left an abandoned
inventory intact. Both controls are reproduced in
`/tmp/lsc-nov28-conflict-scratch-red.log`.

Directory conflict handling now reuses a private scan for each pair and
side. Its owner releases the rows on success and on errors after
scanning begins. The coordinator clears abandoned conflict scans while
it holds the startup lock, before starting reconciliation workers.
The cleanup uses the scan index. The restart test confirms a published
ordinary inventory and its contents remain available after cleanup.

All three conflict regressions passed on native FAT32, exFAT and NTFS3.
Reports are in `.fitness/evidence/nov28-conflict-scratch-lifetime/`.
All 305 enabled drive-backend tests passed. Scoped Clippy passed with the
inherited geography lint allowed, and the daemon, CLI and file manager
targets type-check.


## Active conflict links across restarts and repeated edits

The fault fixture stopped the old path-index insert after variant
installation. The saved conflict could be stranded without that link
if the originals agreed before a retry. A second fixture acknowledged a
conflict, reconciled matching originals, and repeated the earlier concurrent
edits. The old daemon suppressed the second notice. A legacy-link repair
fixture uses a filename with raw Unix bytes. The red controls are in
`/tmp/lsc-nov28-conflict-lifecycle-red.log`.

A transaction registers each conflict and its path link before writing
variants. An acknowledgement dismisses the notice for that occurrence.
Verified matching originals close complete occurrences and remove their
active links. Later concurrent edits can therefore create new records
and choose fresh variant names. Existing conflict histories and receipts
remain available. A one-time startup migration restores missing links
for legacy variant records using their original path bytes. Deletion
versus edit remains a separate acknowledgement.

Native FAT32, exFAT and NTFS3 tests cover faulted registration and
recurrence after reopening the registry. Reports are in
`.fitness/evidence/nov28-conflict-path-lifecycle-commit/`.
All 308 enabled backend tests passed. The daemon, CLI and file manager
targets type-check, and scoped Clippy passed with the inherited geography
lint allowed. The architecture comparison found identical clone signatures
and cycle memberships after the test fixtures shared their setup.


## Recovering a flushed conflict variant receipt

The fault fixture rejected the first variant receipt after the output
file and its directory were flushed. The older daemon kept the file
and lost the original job's confirmed copy count on both a restart and
a direct retry. The red tests are in
`/tmp/lsc-nov28-conflict-receipt-recovery-red.log`.

The writer now records the flushed effect before publishing its receipt
and retiring its copy stage. One SQLite transaction consumes that record,
adds the per-path receipt, and credits the original operation. Startup
can replay the record with no mounted drive, and a direct retry replays
records for that pair. The original job keeps its terminal status and
the retry counts only its new writes. A stop before the flushed-write
record reaches SQLite leaves the earlier installation's attribution
uncertain.

The native FAT32, exFAT and NTFS3 fixtures confirm attribution to the
original job, identity of the retained file, three new receipts on the
retry, and exact receipt counts after another startup. Reports are in
`.fitness/evidence/nov28-confirmed-conflict-copy-recovery/`.
All 310 enabled backend tests passed. The daemon, CLI and file manager
targets type-check. Scoped Clippy passed with the inherited geography
lint allowed.


## RAM growth reservations across tmpfs filesystems

The old admission check rejected both copy requests on a fresh 256 MiB
tmpfs when a dirty RAM copy was already retained on a separate mount.
The failing fixture is in
`.fitness/evidence/nov28-cross-tmpfs-ram-red/guest.log`.

With the fix, the two queued requests yield one ready copy and one
space refusal. A third attempt through a bind mount of that tmpfs is
also refused. The original dirty RAM copy remains readable. The
system still reserves growth for every existing session when checking
available memory.

This fixture and the separate system-memory-pressure, tmpfs-exhaustion,
and native quota/restart checks passed in disposable 4 GiB guests. Reports are in the
`.fitness/evidence/nov28-cross-tmpfs-ram-*` directories.
All 310 enabled backend tests passed. Backend formatting and scoped
Clippy passed with the inherited geography lint allowed, and the
daemon, CLI and file-manager targets type-check. Repository formatting
still reports existing differences in the file-manager toolbar.
The architecture reports have the same clone signatures and
dependency-cycle memberships after normalizing their order.


## Resource explanations before copying to RAM

The status worker applies the admission budgets to the minimum RAM
image for each eligible partition. Shared memory limits, tmpfs inode
limits, and the session count produce a common explanation. A
partition that exceeds its applicable byte or inode budget gets its
own explanation. The allocation worker uses the same checks with
the scanned file sizes and entry count.

The bounded guest showed a larger partition refused while the small
partition remained eligible. It then exercised the configured session
limit, released the slot, exhausted the destination's actual inodes,
and copied successfully after freeing them. The host stopped-FUSE
fixture kept controls and independent sync responsive. It also rejected
the old observation after reconfiguration. Reports are in
`.fitness/evidence/nov28-ram-menu-*` and
`/tmp/lsc-nov28-ram-menu-stalled-fuse.log`.

The egui context-menu test hovers the disabled action, checks its
rendered explanation, and verifies that clicking it leaves the
queue empty. Reopening the menu after resource recovery enables the
action and queues exactly one request. With the packaged media helpers
available, all 1,126 enabled file-manager library tests pass, including
all 16 drive UI tests. All 310 enabled backend tests, seven RAM-pressure
guest cases, and live configuration checks on FAT32, exFAT and NTFS3
pass. The daemon, CLI and file-manager targets type-check. Backend
Clippy passes with the inherited geography lint allowed. The
architecture comparison found no new clone signatures or cycle
memberships.


## No-index policy for image sorting

Image sorting checks drive exclusions before decoding or reusing a
preview hash and again before delivering a result. The disposable
reader also checks policy around its own work. The file manager
clears cached sort values when its policy snapshot changes and
cancels pending hashes, retaining their slots until they return.
Excluded images remain visible in the listing without sort values.

The isolated file-manager test covers cached and fresh admission,
in-flight retirement, and recovery after a rule is removed. The
actual executable's reader test hashes an allowed source, refuses both
request types after publishing an exclusion, and accepts it again
after removing the rule.
The architecture comparison found one fewer clone group, with the
same dependency-cycle memberships.


## Indexing exclusions at operation completion

The workspace suite exposed a race while an image mount was pending
and an older policy observer was held. A configuration job could
report completion just before the coordinator restored the current
indexing exclusions. The prior executable reproduced this outcome in
`/tmp/lsc-portable-policy-completion-old-retry.log`.

The coordinator now requests publication before storing the terminal
operation record. Its immediate exclusion write completes before the
client can observe that record. Alias discovery stays on the
retained observer. The targeted fixture passed 24 consecutive runs
with the fix. Results are in
`/tmp/lsc-portable-policy-completion-reviewed-retry.log`.


## Rebased workspace validation

The clean workspace test run passed 4,051 tests across 50 test runs,
with 211 explicitly ignored cases. It used the locked workspace
dependencies, the packaged media and drive helpers, and two test
threads. The GoAT relocation check also passed with its bundled
companion in the isolated profile. See
`/tmp/lsc-portable-workspace-reviewed-tests.log`. The final image
sorting fixture rerun passed all six tests, and `cargo fmt --check`
passed.

Strict workspace Clippy reports two existing fixed-size chunking lints
in core. Allowing that lint exposes existing studio lints in SVG
comparison and PDF view controls. The targeted file-manager check
reports existing diagnostics in geography, list and viewer code.
Strict Clippy passes for all targets of `clip-drives` and `clip-search`
with `--no-deps`. Logs are
`/tmp/lsc-portable-workspace-strict-clippy.log`,
`/tmp/lsc-portable-workspace-clippy-with-core-allowance.log`,
`/tmp/lsc-portable-relevant-clippy-no-deps.log`, and
`/tmp/lsc-portable-backend-clippy-no-deps.log`.


## Drive exclusions for session answer columns

Answer-column rendering and scheduling use literal exclusions from
the observed drive policy. Live alias checks stay on the search worker.
The worker rechecks before each inference and after verification, so
a newly denied result returns an excluded state without answer evidence.

A policy change cancels the pending job, releases cached cells and
their sort order, and replaces the learned plan cache without waiting
for a worker holding it. The question and column definition remain.
Known folder exclusions stop new work for the whole column. An
unavailable policy pauses answer admission until a valid observation
returns.

The tests cover the real file-manager policy handoff, sorted cached
values, cancellation and late delivery, a held plan cache, an
unavailable policy and resumption after exclusions clear.
The file-manager and search library suites passed 1,128 and 299
tests respectively. Workspace formatting and the all-target build
check passed. Strict Clippy passed for `clip-search` with
`--no-deps`. The architecture comparison found two fewer clone groups
and unchanged dependency-cycle memberships.


## Drive policy changes during worker-backed search

The file manager retires the outstanding query, empties the guarded
result view, and releases its explanations and preview context. It
keeps the accepted query, unfinished draft, and the folder to return
to when search closes. An unavailable observation leaves search
waiting. The next valid observation submits the accepted query.
The Index button uses the observed literal policy for its disabled
explanation. Live alias checks stay on the worker.

The worker compares the registry's metadata fingerprint and cached
policy before delivering preliminary or final results. An equivalent
publication can reuse the same in-memory policy while invalidating
work based on the earlier file. The tests cover that replacement,
late result retirement, and resumption with the original query.

The private Weston/Niri fixture applies and removes an actual drive
rule while the same query stays open. Dark and light runs pass for
both literal search and semantic search over an index built from the
fixture files. The result count changes from two to one and back to
two. The excluded row and excerpt disappear, and the source files
keep their original contents. The runner modes are `--search-policy-only`
and `--indexed-search-policy-only`. The latter uses an installed
embedding runtime and model. Reports and screenshots are in
`/tmp/lsc-srch-ok.wcxR7F/` and `/tmp/lsc-emb-ok.1NvrZW/`.

The updated workspace test run passed 4,053 tests and explicitly
ignored 211. See `/tmp/lsc-portable-search-policy-workspace.log`.
Scoped core/search Clippy passed with the inherited chunk-conversion
lint allowed. The architecture report flagged existing clones touching
edited files and reordered existing cycle members. Comparing clone and
cycle identities found all 4,483 clones and 145 cycles unchanged.

The same workspace build passed 20 native policy cases across five mount
profiles. Four cases per profile cover live editing of equivalent rule
spellings, kernel name matching for folders created after a rule is saved,
bind aliases and relocated mount targets, and a surviving alias after
unmounting the original view. Linux 6.18.65 ran FAT32, exFAT, and NTFS3
with default and case-insensitive options. Linux 7.3.6 ran its `ntfs`
driver with default options. Reports and guest logs are under
`.fitness/evidence/nov28-policy-revision-{lts,kernel-ntfs}-20261128043508/`
and `.fitness/evidence/nov28-policy-revision-ntfs3-nocase-20261128043548/`.

## Recovery of flushed synchronization effects

A successful filesystem mutation now records its common sync effect in
the same SQLite transaction that retires any staging record and saves
a deletion-versus-edit conflict. Publishing that effect commits its
baseline and original job receipt together. Startup and pair retry replay
unpublished effects using the local database. The same transaction
claims the effect and publishes its receipt, so a later replay cannot
count it again. The conflict-variant journal shares this claim and
paging logic. The registry moves to version 6 when it first records a
common effect.

The fault tests cover a worker killed while publishing its second
receipt and a real daemon startup with empty drive inventory. They
also prove that later edits on both sides enter conflict preservation
against the last flushed baseline, and that a file recreated after a
flushed deletion survives retry. Eight tests passed per profile on GPT
FAT32, exFAT, and NTFS3 under Linux 6.18.65 and on the newer NTFS driver
under Linux 7.3.6. Reports and console logs are under
`.fitness/evidence/nov28-common-sync-final-{lts,kernel-ntfs}-20261128044821/`.

Scoped all-target Clippy passed for `clip-drives`. The architecture
comparison flagged existing clones touching edited files. Matching
the clone and cycle identities found all 4,483 clones and 145 cycles
unchanged.

The rebuilt catalog helper mounted a version 6 registry through real
FUSE. A retained open handle detected its changed provider and a new
open read matching content from the newer backup. The schema migration
fixture reopened registry versions 1–6. See
`/tmp/lsc-portable-common-sync-fuse-reviewed.log`.

The final locked workspace run passed 4,055 tests across 50 test runs
and explicitly ignored 211. It used the packaged drive and video helpers
with two test threads. Formatting passed. See
`/tmp/lsc-portable-common-sync-workspace-final.log`.

Items 1.4, 1.5 and 7.1 remain partial. A process can still stop after
flushing an effect and before persisting its confirmation. That gap
requires separate proof from recovery of a recorded effect.

## Reconciliation before a write was confirmed

Ordinary installs that rely on a prior baseline mark the attempt in the
existing staging record before publication. File and symbolic-link
deletions mark the attempt in their quarantine record before moving the
original. A successful confirmation retires the record with the flushed
effect. An unconfirmed attempt sets aside the baseline for its original
pair and path when recovery retires the record. Existing union logic then
preserves a surviving file or both different versions. Recovery keeps
the baseline when it verifies and restores an intact deletion quarantine.
Older records with a missing acknowledged stage use the same conservative
merge. The registry moves to version 7 when it first records an attempt
that relies on a prior baseline.

The disposable worker tests terminate a process after a second file
was flushed and while the confirmation transaction is still open.
They edit both sides including a reversion to the old fingerprint,
reopen the registry, and verify both variants on both sides. No
receipt is inferred for the unconfirmed install. A separate fault
recreates a byte-identical file after deletion and confirms it survives
in both folders. The older missing-stage record, the verified deletion
quarantine, and the completed receipt startup path have separate controls.

Nine tests passed per filesystem on FAT32, exFAT, NTFS3, and the newer
kernel NTFS driver. See the guest reports in
`.fitness/evidence/nov28-uncertain-sync-final-{lts,kernel-ntfs}-20261128050502/`.
The real FUSE provider test reopened a version 7 registry using the
current helper, and the migration test reopened versions 1–7. Scoped
all-target Clippy and formatting passed. The architecture comparison
found no new complexity hotspots, and normalized clone and cycle
memberships were unchanged.

The locked workspace run passed 4,055 tests and ignored 211. Two
playback tests failed with seek or header errors. The unchanged
playback test binary passed all 17 enabled tests with one thread.
See `/tmp/lsc-portable-uncertain-sync-workspace.log` and
`/tmp/lsc-portable-uncertain-sync-media-suite.log`.

The native Btrfs fixture retains a staging record through sync of a
different subvolume and recovers it on the original view. Both the
current scoped record and the legacy unscoped record passed. See
`.fitness/evidence/nov28-uncertain-sync-btrfs-{current,legacy}-20261128050850/`.

The corresponding crash handling for removals of empty directories and
the broader interrupted-operation matrix remain open.

## Recovery after interrupted empty-directory removal

Delayed directory removal now targets the one surviving directory from
the comparison snapshot. It checks the live peer and the surviving
directory's identity, journals the removal before touching the directory,
then rechecks both sides. Directory intent has no staging filename, so
recovery can retire the old baseline without inventorying temporary names.
Flushed removals use the existing completion transaction. A recreated
peer prevents removal, a retained child restores or keeps both parents,
and an unconfirmed removal cannot authorize deleting a recreated
directory on retry.

An injected confirmation fault after the filesystem removal exercises
both copy directions. The test recreates one empty directory, reopens
the registry and verifies that ordinary union restores the other without
adding a confirmed deletion. An interleaving during the intent write
checks that a recreated peer prevents the original from being removed.
The unchanged-child and edited-child controls verify the ordering of
child processing and delayed parent removal.

Six native cases passed per profile across FAT32, exFAT, NTFS3, newer
kernel NTFS and Btrfs. Reports and guest logs are in
`.fitness/evidence/nov28-directory-deletion-final-{lts,kernel-ntfs,btrfs}-20261128051601/`.
Scoped Clippy and formatting passed. The architecture reports retain the
same clone and dependency-cycle identities and show no new complexity
hotspots.

The rebuilt catalog helper also passed the real FUSE provider
replacement and pruning-lease checks. See
`/tmp/lsc-portable-directory-deletion-provider-smoke.log`.

The locked serial workspace run passed 4,058 tests and ignored 211
across 50 test runs. One embedded subtitle playback test failed its
pixel assertion and passed when rerun on its own with the same binary.
See `/tmp/lsc-portable-directory-deletion-workspace.log` and
`/tmp/lsc-portable-directory-deletion-playback-retry.log`.

## Catalog metadata during stalled provider I/O

The catalog uses four request threads with a limit of three active provider
opens and reads. A provider request holds its slot until its filesystem call
returns. Excess requests return EAGAIN. Catalog SQLite and the open-handle
table stay under a short state lock. Provider discovery, validation, manifest
checks and reads run after releasing that lock. A read retains the particular
open provider, including its backup lease, throughout the I/O.

A real FUSE fixture suspends an owned original provider after opening one
file from it and one from a completed file backup. Kernel wait observations
confirm a stalled read and two stalled opens. An independent read succeeds
before saturation. With all three slots held, another open returns EAGAIN
and a directory listing and stat complete. Every held request completes
after the provider resumes.

The backend passed 316 tests. The 13 opt-in FUSE tests passed, including
replacement, pruning-lease and metadata-only checks against the rebuilt
helper. Eleven guest checks covered original-to-file-backup fallback on FAT32,
exFAT, NTFS3 and newer kernel NTFS, plus mounted-image revision checks on
FAT32, exFAT and NTFS3. Reports are in
`.fitness/evidence/nov28-catalog-isolation-{files-lts,files-kernel-ntfs,images-lts}-20261128053509/`.
Scoped Clippy, formatting and the workspace all-target build check passed.
The build check reported the existing future-Rust warning in
`proc-macro-error2 v2.0.1`. Comparing architecture identities found all
4,483 clone groups and 145 dependency cycles unchanged. The separate real
FUSE legacy redaction-lease check passed, and three additional runs of the
stalled-provider test passed.

## Catalog provider root aliases

The provider resolver now admits a recorded directory through a no-symlink
descriptor lookup. It rejects observed catalog mount paths before opening
directory metadata and retains the selected descriptor. File and image revision
proofs use the same guard for backup manifest parents. The existing
parent-relative manifest read still refuses a mounted leaf.

On the host, an owned second catalog is stopped while a client opens a file
from the serving catalog. A symlink replaces the backup root, then its parent.
The previous helper times out on the first replacement. The new helper returns
ENOMEDIUM and serves file metadata for both replacements. Restoring the ordinary
directory restores payload access. The client owner resumes the stopped helper
before reaping a blocked request if the assertion fails.

All 15 host FUSE checks passed. Nineteen guest checks passed, five each on
FAT32, exFAT and NTFS3 and four on the newer kernel NTFS driver. They cover
root, child and manifest bind mounts, the stopped catalog symlink test and
original-to-file-backup fallback. The LTS profiles also exercised mounted-image
revision proof. Guest logs are in
`.fitness/evidence/nov28-catalog-root-aliases-{regression-lts,new-ntfs}-20261128054410/`.
The host FUSE log is `/tmp/lsc-portable-alias-fuse.log`. The backend suite
passed 316 tests with 159 ignored after the concurrent host mount fixtures
finished. The first run reported a changed-input refusal in a backup retry.
The workspace all-targets check, scoped strict Clippy and formatting passed.
The workspace compiler retained the existing future-Rust warning in
`proc-macro-error2 v2.0.1`. The architecture
comparison retains all 4,483 clone groups and 145 dependency cycles with the
same identities. Catalog mount changes during admission and interrupted mount
cleanup remain open in item 6.8.

## Confirmed catalog unmount and startup retirement

The catalog control worker checks the live mount inventory again after the
unmount helper exits. A surviving mount retains its helper, registration and
no-index boundary for retry. A verified removal can complete even when the
helper's exit status reports failure. Startup clears a saved registration with
no live mount through the existing registry transaction.

The owned FUSE control test covers a helper exit with no unmount, a real
unmount followed by a failed helper status, and a registry deletion fault
after a real unmount. The fault leaves the no-index boundary registered. The
next startup clears it with the native unmount command gated and never called.
The native bind-alias gate also verifies that a surviving alias stays managed
after the original mount is removed.

Fifteen host FUSE checks and eight guest checks passed. The guest tests ran
the control and alias suites on FAT32, exFAT, NTFS3 and the newer kernel NTFS
driver. The host evidence is `/tmp/lsc-catalog-control-retirement-final-fuse.log`.
Guest logs are in
`.fitness/evidence/nov28-catalog-control-retirement-final-{lts,new-ntfs}-20261128055206/`.
The backend passed 316 tests with 159 ignored. Formatting, scoped strict Clippy
and the workspace all-targets check passed. The workspace check retains the
existing future-Rust warning for `proc-macro-error2 v2.0.1`.
The architecture comparison found one fewer duplicate group and the same 145
dependency cycles. Abrupt daemon death after native removal and concurrent
mount replacement remain outside this checkpoint.

## Catalog unmount jobs across daemon death

An explicit unmount saves its operation ID, catalog, target, boot, namespace
and kernel mount ID before invoking the helper. The worker rechecks the
addressed mount and verifies its removal by both ID and target. Confirmed
retirement and its operation receipt share a transaction. Startup can also
confirm a registered pending removal from the same boot and namespace when
both the stored mount ID and mountpoint are absent. The operation retains its
original request identity. Older operation rows deserialize with the optional
receipt absent.

The owned daemon fixture stops the unmount helper immediately before and
immediately after the real FUSE unmount. In both cases the test kills the
daemon and reopens its state. The first job stays interrupted while startup
removes the orphaned mount. In the second case, startup retires the stale
registration and reports the original job complete. The test checks the
kernel mount table, retained no-index boundary and idempotent request replay.

Sixteen host FUSE checks passed. The control and managed-alias suites passed
on FAT32, exFAT, NTFS3 and newer kernel NTFS, for eight guest checks. The
host log is `/tmp/lsc-catalog-abrupt-unmount-fuse.log`. Guest logs are in
`.fitness/evidence/nov28-catalog-abrupt-unmount-{lts,new-ntfs}-20261128060049/`.
The backend passed 316 tests with 160 ignored. Formatting, scoped strict Clippy
and the workspace all-targets build check passed. The workspace check retains
the existing future-Rust warning for `proc-macro-error2 v2.0.1`.
The architecture comparison preserves all 4,482 clone groups and 145
dependency cycles. Concurrent mount replacement remains open in item 6.8.

## Catalog provider mount crossings

Recorded provider paths are resolved from retained directories one component at
a time. Same-mount lookups use the kernel crossing guard. At a boundary, a
single-component `O_PATH` lookup obtains a descriptor whose mount ID is read
from procfs. The live mount table identifies that descriptor before the next
lookup or attribute read. The guarded route applies to both new providers and
revalidation of existing file handles. See the [openat2 manual](https://man7.org/linux/man-pages/man2/openat2.2.html)
and the [procfs descriptor information manual](https://man7.org/linux/man-pages/man5/proc_pid_fdinfo.5.html).

The guest attaches a catalog bind over the provider root or its parent after
the initial mount observation, then stops the other catalog. Both lookups
return promptly. A separate real open handle reports ESTALE while a catalog
covers its provider parent and reads the correct bytes once the cover is
removed. A late ordinary bind retains the backup's storage identity.

Fifteen host FUSE checks and 27 guest checks passed. The FAT32, exFAT and NTFS3
guest profiles also exercise mounted-image revision proof. The newer kernel
NTFS profile exercises the late binds and original/file-backup fallback.
The host log is `/tmp/lsc-catalog-provider-crossings-fuse.log`. Guest logs are in
`.fitness/evidence/nov28-catalog-provider-crossings-{lts,new-ntfs}-20261128080403/`.
The backend passed 316 tests with 163 ignored, and all three focused core
mount-identity tests passed. Formatting, scoped strict Clippy and the workspace
all-targets check passed. The existing `proc-macro-error2 v2.0.1` warning remains.
The architecture comparison preserves all 4,482 clone groups and 145 dependency
cycles. Concurrent replacement during a catalog unmount remains open.

## Catalog unmount and parent-directory moves

The registered mount ID and catalog source now identify a view that has moved
away from its saved path. It remains registered and usable, even when an
ordinary mount occupies the previous path. The job reports the observed
location. Restoring the original containing directory allows normal cleanup.

After admission the unmount helper addresses the mount name from a retained
parent directory. The daemon checks the mount table again before launching
the helper and after its result. A reaped helper is released by the worker
even if its saved mount boundary requires further cleanup. The native command
still uses the existing [libfuse unmount helper](https://github.com/libfuse/libfuse/blob/master/util/fusermount.c).

The previous code reported the relocated catalog as no longer mounted and
marked the unmount complete. The repaired guest fixture verifies both an empty
former path and an ordinary bind at that path. It verifies the actual mount
IDs, retained registration, readable catalog metadata, the replacement's file,
and cleanup after restoring the original path. The gated helper fixture also
renames the admitted parent after the command starts, recreates the old
directory with a marker file, and confirms that only the catalog is unmounted.

The original failure is recorded in
`.fitness/evidence/nov28-catalog-relocation-old-code-20261128081048/guest.log`.
Host FUSE and guest reports are in `/tmp/lsc-catalog-relocation-final-fuse.log`
and `.fitness/evidence/nov28-catalog-relocation-final-{lts,new-ntfs}-20261128081642/`.
The backend passed 316 tests with 164 ignored. Sixteen host FUSE checks and 12
guest checks passed across FAT32, exFAT, NTFS3 and newer kernel NTFS. Formatting,
scoped strict Clippy and the workspace all-targets check passed. The workspace
check retained the future-Rust warning for `proc-macro-error2 v2.0.1`.
The final architecture comparison preserves all 4,482 clone groups and 145
dependency cycles, with the unmount preparation and fixture duplication
consolidated.
Concurrent replacement at the mountpoint itself after helper admission
remains unverified.

## FAT32 and exFAT sync with unrepresentable links

The previous sync pass stopped at the first symbolic link the destination
could not create. The owned FAT32 and exFAT fixtures reproduced the missing
later copy in both profiles. See
`.fitness/evidence/nov28-sync-unrepresentable-links-old-20261128082143/guest.log`.

Both the full pass and the event-driven pass now recognize this limitation on
the pinned destination filesystem and continue with independent paths. Jobs
reports an incomplete synchronization with the number of affected paths and
the first path. The original link bytes are retained. Conflict preparation
checks whether both sides can represent the links before installing variants,
including links inside a conflicting directory. Completed common baselines
and per-operation receipts still use the existing commit path.

The native checks cover full and event-driven passes with two unsupported
links, ordinary copies in both directions, a retry with zero additional
copies, and successful convergence after removing the blockers. A leaf
conflict and a directory containing a link keep both originals. A retained
daemon operation records two installed files and 25 bytes, preserves the last
successful sync time, and retains its incomplete status and confirmed counts
after restart. The job completes on a clean retry. The native reports also
exercise existing filename checks across the FAT32, exFAT and NTFS3 profiles.
See `.fitness/evidence/nov28-sync-unrepresentable-links-verified-20261128082533/`.
The backend passed 316 tests with 167 ignored. Formatting, scoped strict Clippy
and the workspace all-targets check passed. The workspace check retained the
existing future-Rust warning for `proc-macro-error2 v2.0.1`. The architecture
comparison preserves all 4,482 clone groups and 145 dependency cycles.

## Byte-exact symbolic-link publication

The original NTFS3 run reported a successful new link with target
`nested\name` even though the destination returned `nested/name`. See
`.fitness/evidence/nov28-sync-link-publication-old-20261128082914/guest.log`.

Sync now uses the existing link staging journal for fresh links as well as
replacements. It compares the staged target's exact bytes before publishing
and checks the installed link through the retained destination directory.
Fresh links use no-overwrite rename where supported. NTFS-3G refused that
rename for a simple dangling link, so the fallback atomically links the
verified staging inode to its final name and removes the staging name.
The fallback operates on the link inode. See
`.fitness/evidence/nov28-sync-link-publication-ntfs3g-20261128083205/guest.log`.

The native tests verify exact targets or a refusal before publication.
A rewritten target leaves the original untouched and receives no baseline.
An unverified stage is kept for review on retry. The delayed-destination
test publishes an ordinary file while the link is staged and checks that
the file remains intact. The host subprocess test kills the sync worker
before publication on fresh and replacement cases and verifies successful
recovery of the acknowledged stage.

The native suites passed on NTFS3, NTFS-3G and newer kernel NTFS, with FAT32
and exFAT regression checks. See
`.fitness/evidence/nov28-sync-link-publication-verified-{lts,ntfs3g,ntfs}-20261128083715/`.
The backend passed 317 tests with 169 ignored. Formatting, scoped strict
Clippy and the workspace all-targets check passed. The existing
`proc-macro-error2 v2.0.1` future-Rust warning remains. The architecture
comparison preserves all 4,482 clone groups and 145 dependency cycles.


## Sync retry after an unverified staged link

The previous NTFS3 retry stopped when it found the stage containing the
rewritten target. See the regression run in
`.fitness/evidence/nov28-rewritten-link-old-lts-20261128084510/guest.log`.

Commit `39f890b6` checks the new link through the retained destination
directory before recording a common-version mutation. A filesystem that
rewrites the link target leaves the source and the destination's final
name untouched. Reconciliation reports the unsupported link and continues
committing independent copies in the same pass.

During recovery, a staged symlink whose creation or target cannot be
verified stays at its recorded path for review. The stage, its intended
destination and their ancestors are protected from comparison and
directory conflict copies. Independent siblings still synchronize. The
recovered record also prevents conflict preservation from creating a new
stage at that destination on each retry. The original journal remains
until the staged entry is cleared or can be verified.

The host regression tests cover a changed stage, an unacknowledged stage,
a sibling in the affected subdirectory, a named-event retry and normal
sync after the retained link is cleared. Native NTFS3 tests verify that
later files copy in the initial pass, later edits copy in both directions
on retry, and the rewritten link never gets a final name or baseline.
The NTFS-3G and kernel NTFS runs also pass, along with applicable FAT32
and exFAT cases. Evidence is in
`.fitness/evidence/nov28-rewritten-link-verified-{lts,ntfs3g,ntfs}-20261128084853/`.

The backend passed 317 tests with 169 ignored. Scoped strict Clippy,
formatting and the workspace all-targets check passed. The architecture
reports contain the same 4,482 clone groups and 145 dependency cycles by
normalized identity. Item 2.6 remains partial for broader filesystem
metadata and mount-option coverage.


## FAT32 sync with oversized files

The old code opened and hashed an oversized sparse file before reporting
the FAT32 limit. The native regression reproduced the open with an inotify
watch on the source. See
`.fitness/evidence/nov28-fat32-sync-old-20261128085255/guest.log`.

Commit `72e27c18` uses the admitted destination filesystem's limit
during full and named observations. It records the oversized file as
metadata and reports the affected path without a common-baseline update.
Only fingerprinted payloads consume the hash budget. The existing byte
limit still rejects a file that grows between metadata inspection and
hashing. The copy path continues to check the actual input size before
staging.

On native FAT32, the regression covers ordinary and named sync, both
paths with a RAM sync hash budget smaller than the refused file, and a
directory conflict containing an oversized file. The source watch
records no payload open. The existing portable file and the local
original remain intact, and independent files copy in both directions.
Shrinking the file below the limit permits normal convergence. Applicable
exFAT, NTFS3, NTFS-3G and newer kernel NTFS filename and symlink checks
also pass. See
`.fitness/evidence/nov28-fat32-sync-verified-{lts,ntfs3g,ntfs}-20261128085708/`.

The backend passed 317 tests with 170 ignored. Formatting, strict scoped
Clippy and the workspace all-targets check passed. The normalized
architecture reports retain 4,482 clone groups and 145 dependency
cycles. The two functions named `capture` retain their individual
complexities. Item 2.6 remains partial for the remaining filesystem
and mount-option matrix.


## Stored filenames during reconciliation

The previous FAT32 and exFAT runs reproduced three failures. An ordinary
file collision stopped later copies, a directory alias merged distinct
source paths, and a named change made variants for two different stored
names. A separate run also reproduced an incorrectly completed conflict
variant whose differently cased children shared one directory. See
`.fitness/evidence/nov28-sync-name-alias-old-20261128090112/guest.log` and
`.fitness/evidence/nov28-sync-name-alias-old-conflict-20261128090503/guest.log`.

Commit `56e4cbf3` distinguishes stored names from alternate filesystem
lookups. A missing literal inventory row with a live alias stops writes
and deletions for that path and its descendants. An exact leaf that
appears after the inventory still triggers the existing changed-destination
failure. Named batches verify the spellings of existing components by
listing affected parents once as needed. An ambiguous lookup triggers
the full comparison. Directory conflict copies take one metadata
inventory of the destination variant so a child already installed
under a different spelling cannot count toward completion.

Native FAT32 and exFAT resume independent copies in both directions,
preserve originals, prevent directory merging and report an incomplete
conflict on retry. The default NTFS3, NTFS-3G, kernel NTFS and Btrfs
controls verify ordinary distinct spellings and applicable conflict
regressions. See
`.fitness/evidence/nov28-sync-name-alias-final-{lts,ntfs3g,ntfs,btrfs}-20261128090832/`.

The backend passed 317 tests with 173 ignored. Formatting, scoped strict
Clippy and the workspace all-targets check passed. The normalized
architecture reports retain 4,482 clone groups and 145 dependency
cycles. The named reconciliation entrypoint went from CCN 26 to 23.
Items 2.4 and 2.6 remain partial for wider interruption, concurrent name
changes, metadata and mount-option coverage.


## Sync with unsupported filenames

The previous FAT32 and exFAT runs stopped after the first refused path.
The NTFS3 run protected the base file and also lost the later ordinary
copy. See
`.fitness/evidence/nov28-unrepresentable-paths-old-20261128091236/guest.log`.

Commit `dcf19d74` reports known unsupported paths before destination
publication. The comparison holds the path and its descendants,
continues independent copies in both directions, and returns the count
and first affected name in the incomplete job report. Named events with
a refused component use a full comparison to include its directory
boundary. Confirmed copies still use the existing durable receipts.

The filename check follows the current FAT or exFAT mount encoding.
It preserves multibyte byte sequences on legacy codepages and permits
VFAT's configured Unicode escape syntax. The dedicated VFAT fixture
uses `utf8=0` with CP932 to exercise a raw byte sequence containing an
ASCII-range backslash byte. The alternate fixture tests a literal
`uni_xlate` spelling. Both round-trip the exact listed name and its
contents. [Linux VFAT name conversion](https://raw.githubusercontent.com/torvalds/linux/master/fs/fat/namei_vfat.c)
and [Linux exFAT name conversion](https://raw.githubusercontent.com/torvalds/linux/master/fs/exfat/nls.c).

The native FAT32 and exFAT regressions cover full and named passes,
refused files and a directory, and recovery after renaming. NTFS3 and
NTFS-3G Windows mode preserve the base file while accepting the later
ordinary write. Default NTFS-3G and the newer kernel NTFS driver
preserve literal colon names in their default configurations. See the
`.fitness/evidence/nov28-unrepresentable-paths-final-{lts,cp932,uni-xlate}-20261128091921/`
and `.fitness/evidence/nov28-unrepresentable-paths-{ntfs3g-default,ntfs3g-windows,ntfs}-20261128091643/`
reports.

The backend passed 318 tests with 175 ignored. Formatting, strict scoped
Clippy, Python and shell syntax checks, and the workspace all-targets
check passed. The normalized architecture reports retain 4,482 clone
groups and 145 dependency cycles. Item 2.6 remains partial for other
mount options, concurrent changes, and broader metadata fidelity.


## Catalog access through older backups

The resolver previously stopped after accumulating 128 eligible provider
records. A regression with 160 newer records pointing to unavailable
directories returned the unavailable-media error even though the matching
file backup was present.

Commit `5b41607a` walks backup registrations in descending rowid pages.
Each page bounds encoded rows and releases its SQL cursor before
opening candidate storage. The reader skips malformed rows and
registrations for other drives. Catalog fingerprint enrichment uses the
same history reader. The indexed and legacy rowid query plans both
avoid a history-sized sort.

The unit regression reaches the matching older backup and repeats
successfully with a malformed record at the front. A real FUSE mount
reads its exact payload after 160 unavailable candidates. Three other
real FUSE checks pass for altered bytes and manifests, retention with a
missing mounted-status record, and independent lookup while another
provider is stalled. FAT32, exFAT and NTFS3 guest tests pass for original
revision changes, file-backup validation and read-only image providers.
See `.fitness/evidence/nov28-provider-history-lts-20261128092652/`.

The backend passed 319 tests with 176 ignored. Formatting, strict
scoped Clippy and workspace all-target compilation passed. The
normalized architecture reports retain 4,482 clone groups and 145
dependency cycles. Item 6.7 remains partial for other cross-driver
precision changes and uncertain revisions.

## Missing files on available catalog providers

The previous real FUSE regression returned `ENOMEDIUM` after deleting a
saved file from the original while its provider root remained available.
The same result occurred when a file was removed from an available
completed backup.

Commit `a29dc1aa` treats a missing file or a changed leaf type as stale
after revalidating the retained provider root. Resolution still tries
matching backups. FUSE dispatches the typed stale and unavailable
outcomes as `ESTALE` and `ENOMEDIUM` respectively. Other open failures
retain their operating-system error where available.

The FUSE regression reads the matching backup after the original file is
removed. After removing the backup registration, it verifies `ESTALE`
for deletion and for a directory or symlink at the old pathname.
When the original provider path is withdrawn, it observes `ENOMEDIUM`
and verifies that the catalog still serves the saved file metadata.
Native FAT32, exFAT and NTFS3 runs verify the mounted-source rename,
backup fallback, stale error and refreshed contents. The nested catalog
boundary checks also pass. See
`.fitness/evidence/nov28-catalog-missing-verified-lts-20261128093546/`.
The wider native suite including read-only image providers passed in
`.fitness/evidence/nov28-catalog-missing-lts-20261128093314/`.

All 320 enabled drive tests and five real FUSE checks passed. Formatting,
scoped strict Clippy and the workspace all-targets check passed.
Normalized architecture reports retain 4,482 clone groups and 145
dependency cycles. Item 6.7 remains partial for other cross-driver
precision changes and uncertain revisions.

## RAM-copy admission in the private desktop

Commit `27eabbb5` adds a focused private Weston/Niri scenario. The test
sets the capacity cutoff to the drive's exact capacity, verifies the
disabled menu action and its tooltip, and confirms a click queues no
copy. It repeats those checks with an eligible drive and an unmet
available-memory requirement. Restoring that requirement and raising the
cutoff one byte above the drive's capacity allows the UI to create a RAM
copy. The test verifies the copied bytes and explicitly discards the
session. Dark and light runs each saved 18 observations in
`.fitness/evidence/nov28-private-ram-admission/`. The normalized architecture
reports retain the same 4,482 clone groups and 145 dependency cycles.

The workspace run at `e955216c` passed 4,062 tests across 50 targets,
including all 320 enabled drive tests. It ignored 231 and failed two video
tests. The video-format test passed after supplying the bundled Timelens
helper from the shared checkout with the matching patch. The subtitle
playback test's invalid-header failure did not recur on isolated retry.
Logs are in `.fitness/evidence/nov28-workspace-gate-e955216c/`.
`cargo fmt --check` passed. The optional `--all` format check also visits
unchanged vendored sources and reports preexisting formatting differences.

## Workspace rerun with bundled video helpers

The second serial workspace run used Timelens and video-strip from the
shared checkout. All 36 unit and integration targets finished with 4,044
passing tests, 231 ignored and no failures. The command session ended
during the doctest phase. A separate workspace `--doc` process completed
all 14 doctest targets with 20 passing tests. Both video tests that failed
in the initial run passed in this full unit and integration run.
See `workspace-with-helpers.log` and `workspace-doctests.log` in
`.fitness/evidence/nov28-workspace-gate-e955216c/`.

## Abrupt daemon restart with Files open to offline RAM

The private desktop fixture kept Files open while killing the drive-service
process. The edited RAM file was readable after the replacement service
remounted it. In both appearances, ext4 repair also created a root-owned
`lost+found` directory that made the RAM inventory partial and blocked
export. The failing reports and screenshots are saved in
`.fitness/evidence/nov28-ram-recovery-fsck/before-fix-{dark,light}/`.

Commit `d5ffb276` recognizes creation of `lost+found` by the successful check
of the pinned image and reuses the bounded empty-directory cleanup before
remounting. `debugfs rmdir` preserves a nonempty recovery directory. A native
FUSE test also verifies an existing empty user directory survives a dirty
restart. A separate disposable-image probe confirms that e2fsck can still
refuse repair when a preexisting ordinary file occupies `lost+found`. The
probe retains that file.

Commit `9563150b` lets the owned test fixture restart with its source absent.
Both private desktop runs then refreshed the same offline RAM address,
read the exact edited bytes, and verified no repair directory appeared.
Each run exported the edit while preserving the previous drive-sync
confirmation. Returning the source confirmed writeback and cleared the
pending full check. The final reports contain 21 observations per appearance
in `.fitness/evidence/nov28-ram-recovery-fsck/`.

All 320 enabled backend tests, the explicit native FUSE test, formatting,
scoped Clippy and the workspace all-targets check passed. Scoped Clippy used
the existing geography lint allowance. Normalized architecture reports
retain the same 4,482 clone groups and 145 dependency cycles.

## Ordinary `lost+found` files in RAM copies

Commit `3382f791` uses an anonymous profile for each check of a retained
RAM image. The profile declines the e2fsck request to unlink a file or
symlink at `/lost+found` and permits the check to continue. Other checks
use e2fsck's defaults. The image identity, lock, preen result checks and
empty repair-directory cleanup still apply.

Disposable dirty-image probes kept the named file and symlink intact.
The same profile fixed an invalid link count and rejected an unattached
inode. The latter probe verified the exact bytes of both the named file
and the unattached payload after the failed repair. The real FUSE test
kept first an empty user directory and then an ordinary file with the
same name across separate server kills. The 4 GiB LTS guest wrote the
ordinary file through a still-open descriptor, killed the daemon owner,
remounted the RAM image and verified exact bytes after drive writeback.
The same guest test also passed its original new-file, replacement and
8 MiB write cases. The private dark desktop regression passed all 21
observations for the ordinary offline restart, export and reconnection
case where no user entry occupies `lost+found`.

All 320 enabled backend tests passed. Formatting, the workspace
all-targets check and scoped Clippy passed with the existing geography
lint allowance. Normalized architecture comparison retained all 4,482
clone groups and 145 dependency cycles. Evidence is in
`.fitness/evidence/nov28-ordinary-ram-repair/`.

## Live file-backup progress, cancellation and retry

The private fixture registered a real small active file backup through the
review dialog, held the last file during its final write chunk and left the
ordinary Files client connected to the drive service. The old build observed
the cancellation and retained the previous completed version. It still
installed the unverified last file inside the incomplete staging tree before
cancellation stopped verification. The old Jobs row also displayed scan
bytes alongside the confirmed bytes under a generic progress label.

Commit `267917c8` checks cancellation after the payload stream returns and
before preparing or installing the file. The focused backend regression
holds that final chunk and checks that the last file is absent from staging
and the prior backup remains unchanged. Commit `9e45e620` shows the source
inventory separately from the confirmed file and byte counts in Jobs.

The desktop acceptance in `a4dccb8a` confirms four inventoried entries and
two confirmed files totaling 100 bytes in the running job. It clicks
**Cancel remaining work**, verifies the retained receipts and prior current
version, then checks that a new job publishes the updated files without
changing the earlier backup. Dark and light runs each captured 13
observations. Reports, screenshots and the pre-fix operation are under
`.fitness/evidence/nov28-backup-progress/`.

The native file-version and timestamp test passed with FAT32, exFAT and
NTFS3 sources in the disposable guest. All 16 drive-related Files tests,
workspace all-target compilation, formatting and scoped Clippy passed.
The first serial backend run failed an image-control shutdown assertion.
Four isolated invocations passed, and the full serial retry passed all 321
enabled backend tests. Normalized architecture reports retain the same
4,482 clone groups and 145 cycles. The per-file cancellation check adds
one branch to the existing copy routine.

## Image-control checkpoints with a competing registry writer

The earlier serial suite intermittently retained an image-control journal
after the held worker returned. A focused test reproduced a checkpoint
failure by holding an unrelated registry write open. SQLite returned
`SQLITE_BUSY` immediately when the deferred reader tried to upgrade to a
writer, before the connection's busy handler could wait for the commit.

Commit `47c50c6c` reserves the SQLite writer before reading the ownership
and identity records used by an image-control update. The short write
transactions cover admission, origin binding, checkpoints, settlement,
recovery notices and retirement metadata. Filesystem and native authority
work remain outside those transactions. The regression proves that both
checkpoint persistence and journal removal wait for the unrelated writer,
then revalidate and record the outcome.

Real UDisks2 tests passed on FAT32, exFAT and NTFS3. They cover
cancellation after loop attachment, completed mount and detach results,
and retirement retries with simulated missing metadata or a retained
reader. The first combined run exposed a fixture assumption about the
original mount address. Commit `cdfe4751` makes the tests resolve the
current mount by verified partition identity. Both native tests then
passed together on each filesystem in one disposable guest.

The deterministic test fails with the previous transaction mode and passes
with the fix. All 322 enabled backend tests, formatting, scoped Clippy and
the workspace all-targets check passed. Normalized architecture reports
retain the same 4,482 clone groups and 145 dependency cycles. See
`.fitness/evidence/nov28-image-control-writer/`.


## Live partition image progress and cancellation in Files

The image worker used the first throttled progress update for the zero-byte
phase marker. An image held after its first successful read and write could
therefore show zero bytes in Jobs. Commit `da419bba` records the phase and
resets its count together. The first nonzero copy update can publish
immediately. Jobs shows copied or verified partition bytes against the
partition size while either phase is running.

The desktop acceptance starts Files in a private nested compositor in the
disposable KVM guest. It opens the image review through the partition menu,
requests a remount, and confirms Jobs shows 262,144 of 268,435,456 bytes
with an active cancel button. Cancelling releases the held writer, and the
scenario checks the cancelled outcome and the absence of a published image.
An explicit IPC retry produces an image at the partition-UUID destination.
Its size and SHA-256 match the original unmounted partition and the saved
current-version metadata.

FAT32 and NTFS3 passed in both appearances and confirmed restoration of the
mounted state. The guest UDisks used the exFAT FUSE helper when remounting
the kernel exFAT source. A focused run confirmed that Files reports the
mount-driver difference, retains the cancelled job, removes the partial
stage, and verifies the retried image. This guest uses a local authorization
rule for its fixture, so the interactive desktop authorization gate
remains open.

Use `scripts/drive_tools/vm_image_desktop.sh` with the existing
`scripts/portable_drive_vm.py` runner and a caller-owned empty state disk.
Pass the debug directory containing Files and the test-support drive
fixture, the English Tesseract data directory, and the appearance. An
optional filesystem argument selects `vfat`, `exfat`, or `ntfs3`.
The state disk receives a tar of reports, logs and selected screenshots.
Evidence is under `.fitness/evidence/nov28-live-image-jobs/`.

All 322 enabled drive backend tests, 16 Files drive tests, 24 focused
backup tests, the workspace all-targets check, and scoped Clippy passed.
A separate emulated USB run verified nonzero progress during a held
copy and preservation of the prior image after transport removal. The
file-backup progress workflow also passed again. Normalized architecture
reports retain the same 4,482 clone groups and 145 dependency cycles.


## Interactive image authorization from Files

Commit `8dd2ea93` adds an isolated desktop test for the PolicyKit
challenge during partition imaging. Files and its drive IPC fixture run
as an unprivileged guest account. The existing image code requests
`Block.OpenForBackup` on a real UDisks system bus. The test registers
PolicyKit’s `pkttyagent` for that fixture process and shows its prompt in
a terminal in the private compositor. The guest generates a temporary
password and checks it using PAM. The account and its authority
configuration live inside the guest.

The dark and light runs select the image action from the actual drive
menu and confirm through the drive IPC that the job retains a zero-byte
authorization phase before the password is entered. Dismissing the prompt returns UDisks’ authorization
refusal, completes the job as failed, restores the mount and leaves the
current-image pointer and payload absent. A second request, selected using
the remounted volume’s sidebar label, accepts the password and publishes
a partition-sized image whose SHA-256 matches the current-version record.
Separate native probes also confirm the actual UDisks grant and refusal
from the unprivileged account.

Run the existing desktop guest entry point with `authorization` in place
of the optional filesystem argument. The fixture uses FAT32 and records
screenshots and reports in its caller-owned evidence archive. This
exercises a process-scoped agent. The next checkpoint covers discovery of the login session’s agent
by the installed systemd user service.
Reports are under `.fitness/evidence/nov28-desktop-authorization/`.
The Files file-backup progress regression, workspace all-targets check,
fixture Clippy and script syntax checks passed.


## Installed user service and login-session authorization

Commit `d6262927` boots a network-free drive guest with systemd, logind
and the packaged D-Bus broker. It creates a Wayland login session through
`pam_systemd`, installs the shipped unit using `launch.sh install-service`,
and verifies that the rebuilt daemon runs in the user-service cgroup
outside the login-session scope. A fixture-only unit drop-in connects the
daemon to the private compositor and runtime. The KDE PolicyKit agent
registers for the login session.

With the service running, selecting the partition-image backup in Files
routes the UDisks read request to that session agent. The D-Bus trace
contains a `BeginAuthentication` call for each attempt. The first prompt
is dismissed in the dialog. The job records authorization refusal,
restores the mount and publishes no image. The second prompt accepts the
temporary guest password through PAM and publishes a partition-sized
image whose SHA-256 matches the saved current-version record.

The dark and light fixtures passed. The rebuilt daemon and CLI, workspace
all-targets check, and all 13 Python VM and hotplug tests passed.
Use `scripts/portable_drive_vm.py --systemd` with
`scripts/drive_tools/vm_image_login.sh`, an owned evidence disk, and the
debug build directory, English Tesseract data directory and appearance
as guest arguments. Reports, prompts, authentication traces and cgroup
proof are under `.fitness/evidence/nov28-systemd-drive-authority/`.


## USB removal at the partition-image preparation boundaries

The original native fixture paused immediately before invoking the
unmount authority. After USB removal and return, the kernel reused
`/dev/sda1` and the legacy mount ID. UDisks unmounted the returned
filesystem using the reused device name. The later device check
prevented image publication, but the returned mount had already been
lost. The failing guest log is under
`.fitness/evidence/nov28-image-preparation-hotplug/lifetime-vfat-before_unmount/`.

Commit `4b13a46b` chooses the admitted disk sequence's udev link for the
filesystem authority request when one is available. It also refreshes
the device and expected mount immediately before constructing the
request. Once a request uses a disk-sequence link, a later disappearance
of that link leaves the same selector in the request. Compatibility
with older udev installations without those links uses the fresh
inventory check and the observed device path.
[udev disk-sequence paths](https://github.com/systemd/systemd/blob/main/src/shared/dissect-image.c)
[UDisks device selection](https://github.com/storaged-project/udisks/blob/master/tools/udisksctl.c#L2803)

The disposable USB guest removes and reinserts the same media at four
points. It pauses before the native unmount authority, after building
the unmount command but before UDisks lookup, after an actual successful
unmount, and before exclusive image-read authorization. Each point
passed with FAT32, exFAT, and NTFS3. All twelve runs reused
`/dev/sda1`, reported a different disk sequence, and preserved the
returned mount's non-reused ID. The interrupted operation copied zero
bytes, published no image, and left no staged image. A restart retained
its failure message. A new backup request produced a byte-matching image
of the returned partition.

The native authority and temporary read-only file-collection regressions
passed for all three filesystems. The preparation matrix is under
`.fitness/evidence/nov28-image-preparation-hotplug/`.

The installed-user-service desktop regression passed approval and
dismissal with the rebuilt daemon. All 322 enabled drive backend tests,
the workspace all-targets check, formatting and scoped Clippy passed.
Normalized architecture reports retain 4,482 clone groups and 145
dependency cycles with the same memberships.

## Authorization wait after UDisks device lookup

The owned USB guest reproduced a further lifetime failure on UDisks 2.12.0.
A native unmount selected the admitted disk-sequence link and displayed a
real PAM password prompt. The guest removed that partition, detached its
old mount and returned the same media as /dev/sda1 with a new disk sequence
and unique mount ID. Supplying the password completed the old request and
unmounted the returned filesystem. The reproduction log is
`.fitness/evidence/nov28-image-preparation-hotplug/auth-probe-vfat-3/guest.log`.
UDisks retains its resolved block object through authorization and then
calls the filesystem unmount operation using its stored device or mount
name. See the [UDisks 2.12 unmount implementation](https://github.com/storaged-project/udisks/blob/udisks-2.12.0/src/udiskslinuxfilesystem.c#L1604).

Automatic filesystem mount/unmount requests now pass
`--no-user-interaction`. An authorization-required response produces a
retained permission failure, allowing the user to mount or unmount through
their desktop and retry. The image descriptor still uses OpenForBackup
with its existing interactive authorization. This is an interim limitation.
A guarded interactive filesystem authorization flow remains required before
the related plan checkpoints can be complete.

The new `vm_usb_unmount_authority.sh` guest exercises the real application
service with a nonprivileged account and guest-only PolicyKit rules. On
FAT32, exFAT and NTFS3, the authorization-required unmount refused promptly,
retained zero copied bytes and no published backup, and preserved the
original mount. Removal and return reused /dev/sda1 with a new disk sequence.
Restart retained the failure and preserved the returned unique mount ID.
After an explicit unmount, a fresh request produced a full image whose
SHA-256 matched the partition. Evidence is under
`.fitness/evidence/nov28-image-preparation-hotplug/refusal-*`.

Partition comparisons also ignore the display label while retaining all
device, disk-sequence, filesystem and partition identity checks. This allows
the existing native desktop fixture's presentation label to coexist with the
fresh inventory check.

Scoped formatting and Clippy pass. The backend suite passed 321 enabled
tests and failed one because the invocation omitted the built RAM helper
path. That exact test passed with LITTLE_CLIP_RAM_FS_HELPER and
LITTLE_CLIP_DRIVE_MOUNT_HELPER configured. The architecture comparison
retains 4,482 clone groups, 145 dependency cycles, average complexity 3.53
and maximum 274. It flags reordered cycle findings in unchanged files;
the new test adds four functions and the comparison reports 87 added lines.

## Administrative unmount helper after authorization

The packaged catalog helper now also accepts a partition-unmount invocation.
When ordinary noninteractive UDisks unmount requires permission, the retained
worker requests administrative authorization through pkexec. The helper starts
after that authorization and checks the recorded unique mount ID, device facts,
partition identity and kernel disk sequence against fresh observations before
issuing the noninteractive UDisks request. It shares the existing helper
executable resolver. The daemon continues to run with its ordinary user identity.

The native guest checks authorization refusal, failure retention across restart,
and successful helper authorization followed by a byte-verified image. It also
invokes the helper with a retired mount ID and then with the returned mount ID
but the retired disk sequence. Both must refuse while preserving the returned
mount. PolicyKit approval in this automated native fixture uses a guest-only rule.
The real password-agent, installed-user-service and removal-during-prompt
acceptance still need to exercise this new helper path. Automatic restoration
mount requests still retain the permission-required limitation described above.
[PolicyKit pkexec authorization and execution](https://www.freedesktop.org/software/polkit/docs/latest/pkexec.1.html)

The final helper matrix passes FAT32, exFAT and NTFS3 with both stale-record
checks and the successful authorized retry. Logs are under
`.fitness/evidence/nov28-image-preparation-hotplug/helper-final-*`.
The enabled backend suite passes all 322 tests with the packaged helper
paths configured. The final mount-ID guard additionally passes the native
matrix. Final scoped Clippy, formatting, Python compilation and shell syntax
checks pass. Reusing the helper resolver removes the initially introduced
clone. Architecture comparison retains 4,482 clone groups and 145 cycles,
with average/max complexity unchanged at 3.53/274. Its remaining raw findings
touch existing service clones and reorder cycles in unchanged files.

## Real PAM authorization for the partition-unmount helper

The owned USB guest now registers pkttyagent for its application service
process and requires a real PAM password for pkexec. The guest-only policy
permits the subsequent image descriptor so each case isolates administrative
unmount authorization. It generates a temporary account password inside the
guest and supplies it through the agent's private terminal.

All nine cases pass on FAT32, exFAT and NTFS3. Approval unmounts the admitted
partition and publishes an image matching its full SHA-256. Dismissal retains
the original unique mount ID and reports a terminal failure with zero copied
bytes. For hotplug, the agent displays its password prompt before the guest
removes the USB partition and returns it at the same /dev/sda1 name. The disk
sequence and unique mount ID change. Supplying the password then starts the
helper, which refuses the retired mount ID, retains zero copied bytes and
preserves the returned mount. Logs are under
`.fitness/evidence/nov28-image-preparation-hotplug/password-{vfat,exfat,ntfs3}-{approve,decline,hotplug}/`.

The reusable guest account setup now supplies a PAM session entry for pkexec
and labels only the FAT32 desktop fixture. The password tests reuse the native
fixture's owned process lifetime and mount helpers. Python compilation, shell
syntax and diff checks pass. Architecture comparison retains 4,482 clone groups
and 145 cycles with unchanged average/maximum complexity. The installed
systemd user-service desktop scenario still needs this helper's real agent
path, and permission-required restoration mounts remain incomplete.

## Installed-service desktop authorization for administrative unmount

The installed user service now passes real desktop password dismissal and approval
for the pkexec unmount helper in dark and light appearances. The isolated login
session has the registered KDE PolicyKit agent, while the actual daemon remains
in its user manager's app.slice/little-screen-clip.service cgroup. Dismissal
retains the mounted source and records an unmount-stage failure with zero copied
bytes and no image. Approval completes image verification and publication.
Evidence, screenshots, the user-unit proof and D-Bus registration traces are in
`.fitness/evidence/nov28-systemd-drive-authority/unmount-{dark-2,light}/evidence/`.
The repeatable entrypoint is `vm_unmount_login.sh` with the same three arguments
as `vm_image_login.sh`. Both guests completed successfully without a timeout.

The initial boot wrapper attempted /bin/bash before the shared boot script
created that path. Switching the wrapper to /usr/bin/bash fixed the disposable
guest startup. The screenshots also expose the serialized partition record in
PolicyKit's default command display. Moving that record to bounded standard
input remains a presentation improvement before final acceptance. Permission-
required restoration mounts and the broader acceptance matrix remain open.

## Bounded partition admission on the helper's standard input

The retained unmount request now supplies its partition record and unique mount
ID on standard input. The helper accepts at most 64 KiB and rejects empty,
malformed or oversized records before requesting an unmount. Its command line
contains only the executable and the unmount operation. The installed-service
light-appearance rerun passes dismissal and approval with this protocol, and
the captured prompt and D-Bus command display contain no serialized partition
record. Evidence is in
`.fitness/evidence/nov28-systemd-drive-authority/stdin-unmount-light/evidence/`.

A real PAM approval passes in the native guest. The native helper regression
also passes invalid-input refusal, retired mount and disk-sequence checks,
restart retention and a byte-verified retry. Those logs are under
`.fitness/evidence/nov28-image-preparation-hotplug/stdin-{password,native}-vfat/`.
Scoped Clippy, formatting and Python compilation pass. Architecture comparison
retains 4,482 clone groups, 145 cycles and average/max complexity 3.53/274.
The desktop scenario's flow complexity is 11 after sharing the authorization
phase waiter and separating its unmount refusal verification.

The final enabled backend rerun passes all 322 tests, with 181 environment-
specific cases ignored by the normal runner. The native and installed-service
checks above separately exercise the changed authority transport.

## Administrative authorization for mounted-state restoration

Permission-required mount requests now use the packaged administrative helper
after the password prompt. The helper parses its bounded admission record and
revalidates the partition before requesting a noninteractive UDisks Mount. It
reuses the existing D-Bus connection/proxy/device lookup and retains the accepted
filesystem driver, Btrfs subvolume ID, pathname options and read-only preference.
The transient mounted-view record uses core's lossless Unix path codec.
A regression test round-trips a non-UTF-8 Btrfs subvolume path and its options.

The initial native test exposed that mounting as root made the restored
filesystem inaccessible through root's media directory. The helper now asks
UDisks to mount as the account identified by pkexec's PKEXEC_UID. It resolves
that UID through the existing system account utility and uses UDisks' as-user
option. The actual authority call remains noninteractive after the fresh
partition check.
[UDisks 2.12 caller and effective-user handling](https://github.com/storaged-project/udisks/blob/udisks-2.12.0/src/udiskslinuxfilesystem.c#L1301)

All nine real PAM restoration cases pass on FAT32, exFAT and NTFS3. Approval
restores ordinary-file access for the requesting account on FAT32 and NTFS3.
The exFAT fixture likewise verifies user access and retains the existing
explicit warning when UDisks substitutes fuseblk for kernel exfat. Dismissal
retains the completed image and records MountRestoreFailed. Removing/reinserting
the partition during the password prompt preserves the returned mount, retains
the completed image and reports failed restoration. Every case verifies the
published image checksum and current reference. Logs are under
`.fitness/evidence/nov28-image-preparation-hotplug/mount-final-{vfat,exfat,ntfs3}-{approve,decline,hotplug}/`.

The private non-systemd authority fixture also needs the conventional /var/run
link to /run because pkexec clears its custom bus-address environment. Its
initial missing-link failure is recorded in mount-password-vfat-approve-2.
The subsequent fixtures use the actual default system-bus address. Installed-
service desktop acceptance of the restoration prompt remains pending.

All 323 enabled backend tests pass, including the new lossless mounted-view
round trip. Final scoped Clippy, formatting, Python compilation and shell syntax
checks pass. The final serialized-helper build also passes real PAM restoration
approval with user-level file access. Architecture comparison retains 4,482
clone groups and 145 cycles. The initially reported CCN=16 mount entrypoint now
uses a focused account resolver and measures 13. All password-fixture functions
measure at or below 15. Remaining raw duplication/cycle findings refer to
existing blocks in files whose exports changed and reordered unrelated cycles.


## Installed-service desktop restoration authorization

The installed user service passes restoration-password approval and dismissal
in dark and light appearances. Approval restores a mount that the requesting
user can read. A second backup then reaches its own restoration prompt.
Dismissing that prompt records complete_with_warning and MountRestoreFailed,
while the current image and previous completed image retain their checksums.
Both guest reports pass and retain the real login-session agent registration,
service cgroup proof, screenshots and D-Bus authorization trace. Evidence is in
`.fitness/evidence/nov28-systemd-drive-authority/mount-{dark-2,light-2}/evidence/`.

The initial runs rendered the actual prompt but failed full-window OCR of its
title. Their captured failure screenshots establish that the application was
waiting correctly. A focused title-region check reads the same required text
and the reruns complete all original assertions. The repeatable entrypoint is
vm_mount_login.sh with the same build, tessdata and appearance arguments as the
other installed-service tests. The recorded trace includes the administrative
helper command and UDisks' mount-other-user authorization for as-user mounting.

Plan items 5.1 and 5.5 are complete against their stated behavior. Coordination,
busy-source refusal, exact review estimates and declined-before-copy behavior
have backend, native and desktop evidence. Restoration remains conditional on
both the user's request and this operation's confirmed unmount. Existing
cancellation/recovery tests and native lifetime-change cases cover retained
outcomes, and the new desktop checks close the outstanding UI authorization
gate. Driver and subtree checks continue to preserve completed images while
reporting an observed substitution as a restoration warning. Image-delta
verification/interruption work under 5.4 and the other partial plan rows remain
unfinished.

Final syntax/compilation and diff checks pass. The architecture comparison
retains 4,482 clone groups, 145 cycles and average/max complexity 3.53/274.
The new restoration scenario measures CCN 6 and its dispatcher measures 12.
Raw regression findings touch existing exported blocks and reorder unrelated
cycle observations without increasing clone or cycle counts.


## USB interruption during image verification and Btrfs deltas

The existing one-shot image checkpoint can now pause either copying or
verification after 1 MiB. The verification checkpoint confirms that the staged
image already matches the entire partition before physical USB removal. These
hooks compile only for tests and the explicit test-support feature.

The native fixture reuses the previous-image interruption checks for both
phases and both destination types. A private Btrfs destination uses the same
loop-backed setup as the other image guests. The interrupted operation must
retain the old image, manifest, current-reference bytes and backup registration,
clean its staging record/file, and refuse restoration of a returned disk lifetime.
A service restart must retain the exact failure. A fresh request then publishes
a new image, preserving the previous image's checksum. On Btrfs, that retry
must use the delta path and write less than one eighth of partition capacity.

The initial verification probe encountered a deliberately held checkpoint
before the throttled status had published a positive verified-byte count. The
test now checks the actual checkpoint position and full staged/source equality,
while allowing the current verification progress notification to still be zero.
A separate matrix run was refused during asynchronous preparation after an
external remount. The fixture now waits for the daemon's published inventory to
observe that mount before requesting the next backup, using the existing status
waiter. The initial probe failure, admission refusal and subsequent evidence
are retained in the ignored evidence folder.


The final matrix passes all twelve cases: FAT32/exFAT/NTFS3 sources, ordinary
or Btrfs destinations, and copying or verification interruption. Logs and
runner reports are under
`.fitness/evidence/nov28-image-verification/observed-{vfat,exfat,ntfs3}-{ordinary,btrfs}-{copy,verify}/`.
The corresponding repro wrapper is
`.fitness/evidence/nov28-image-verification/run-case.sh`, and the committed
guest entrypoint and exact test names are documented in VM_TESTING.md.

All 323 enabled backend tests pass, with 182 native/environment cases ignored
by the normal runner. Final scoped Clippy, formatting, diff and shell syntax
checks pass. Architecture comparison retains 4,482 clone groups and 145 cycles,
with average/max complexity 3.53/274. The image collector's measured CCN increases
from 17 to 18 for the test-only phase checkpoint dispatch. That dispatch selects
the actual copying or verification checkpoint and is required for the new
interleaving. The shared native fixture measures CCN 6, and the Btrfs guest setup
is reused by both image runners. Raw clone findings touch an existing block in
the modified backup file and reordered cycles in unrelated files.

Plan item 5.4 now meets its image-delta and interrupted-version preservation
requirements. The remaining partial rows, including backup retention and
concurrent catalog-provider recovery, continue to define unfinished work.


## Unprivileged Btrfs retention recovery and live readers

The seven retirement crash boundaries now run against actual Btrfs versions as
an ordinary UID in a disposable guest. The new boundary stops after the retired
snapshot's read-only flag is cleared but before its first payload deletion.
Partial/payload-gone/manifest-gone probes follow the same unsealing step as the
production VFS fallback. Recovery reopens the store twice, completes cleanup,
and keeps the current version's bytes and EROFS write control intact after every
boundary. The original ordinary-only probe failed on its attempted modification
of the still-sealed snapshot; that failure is retained as original-recovery.

The native Btrfs runs also pass actual owner-level deletion fallback, a real
separate-process FUSE reader whose catalog status record is removed, and active
publication/image-control references. The active-reference test also checks
that a staged payload remains intact while old completed versions are pruned.
The missing-status reader stays readable and pruning is refused until its handle
and helper close. These checks exercise backup storage on Btrfs independently
of the source drive's filesystem.

Both 10,000-file maintenance scenarios pass on Btrfs as the ordinary UID.
Configure and an independent sync pair complete while cleanup remains active.
Explicit pruning cancels and retries. Automatic startup cleanup survives a
shutdown/restart and finishes without converting shutdown cancellation into a
user pause. Source inventory is offline during those tests. The two cases take
22.99 and 22.42 seconds in their guest test processes.

Evidence is under
`.fitness/evidence/nov28-btrfs-retirement/final-{recovery,fallback,readers,active,prune,startup}/`
and confirmed-recovery. The committed vm_retention_btrfs.sh entrypoint accepts a
build directory, the Cargo-reported test executable and a documented scenario.
All 323 enabled backend tests pass. After expanding the active-reference case,
all eight enabled retention-specific tests pass, and the active/recovery Btrfs
reruns pass again. Scoped Clippy, formatting, diff and shell syntax checks pass.

Plan item 4.6 is complete against its stated behavior. Allocation savings and
immutable old versions have the native evidence recorded under 4.4/4.5.
Retention now has direct evidence for unreferenced-version cleanup, active-stage
and provider protection, interruption recovery and coordinator responsiveness.
Other partial rows, including catalog provider replacement and index aliases,
remain unfinished.

Architecture comparison retains 4,482 clone groups, 145 cycles and average/max
complexity 3.53/274. No production mechanism changed in this checkpoint. The raw
comparison flags reordered cycle observations in unrelated files. The expanded
recovery test measures CCN 4, its abrupt-exit probe 8, and the active-reference
test 2. All seven saved guest reports above were checked for success, no timeout
and exactly one passing selected test.


## Catalog target replacement after unmount admission

The new explicit guest regression runs both catalog helpers and the service as
UID 65534. It pauses only an already admitted `fusermount3 -u` request, externally
unmounts the original owned catalog, and mounts a second saved catalog at the
same directory. Releasing the original request unmounts the second catalog and
records `complete` with `CatalogUnmount::Confirmed`. This is a confirmed defect,
not a passing acceptance check. The parent-directory pin protects renames but
does not protect reuse of the mountpoint leaf while the native helper waits.

The reproducer is
`service::tests::catalog_controls::catalog_unmount_keeps_a_replacement_mounted_after_helper_admission`;
`scripts/drive_tools/vm_catalog_replacement.sh` runs it only in an owned disposable
guest. It is explicitly ignored in ordinary host runs and currently fails against
production teardown. Evidence is
`.fitness/evidence/nov28-catalog-target-replacement/scoped-gate/guest.log`:
replacement mount 30 disappeared and the operation falsely reported success.
A final rerun under confirmed-regression reproduces the same failure (guest
exit 101, no timeout) after reverting the temporary permission probe. The earlier
original run gated mount creation as well as unmount and is not
proof of this defect; the shared wrapper now gates unmount invocations only.

All 323 enabled backend tests still pass (183 explicit fixtures ignored), and
scoped Clippy passes with the existing chunks-exact lint exception. Item 6.8
remains partial. A prelaunch mount check alone cannot fix the reproduced race;
replacement must be prevented through actual helper exit or teardown must target
the retained mount rather than its reusable pathname.

A separate temporary permission-reservation probe passes in the same native
fixture: retain the ordinary mountpoint directory before mounting, set that
underlying directory to mode 000 through its retained descriptor after the
catalog is live, then attempt replacement during the delayed unmount. The live
catalog remains readable, external unmount succeeds, the second helper refuses
with EACCES, and the delayed original request finishes. Evidence is
`.fitness/evidence/nov28-catalog-target-replacement/permission-probe/guest.log`.
This probe was reverted from source after the experiment; it is not a production
fix or passing evidence for item 6.8. Such a design would still need durable
reservation ownership, original permission recovery, actual helper-exit tracking
across daemon death, and safe legacy-mount handling before shipping.

The architecture comparison retains 4,482 clone groups, 145 cycles and
average/max complexity 3.53/274. Its raw regression classification includes four
short existing setup/teardown similarities touching the modified test and
reordered unrelated cycle observations; the baseline and comparison vectors are
identical. Workspace-wide `cargo fmt --all --check` currently reports extensive
formatting differences in vendored dependencies; it is not a passing gate.
The changed Rust test is checked separately. No vendor formatting was changed.


## Catalog target reservations and sole-owner native teardown

The ordinary-user replacement regression now passes against production code.
A new catalog control journal records the hidden ordinary directory's persistent
identity, original permissions, a persistent lease-file identity and the ready
catalog's boot/namespace/non-reused mount lifetime. The hidden directory stays
mode 000 while the visible read-only FUSE catalog remains readable. During an
accepted unmount, a separate journaled parent guard removes write permission.
A second helper cannot mount into the underlying slot, and an ordinary owner
cannot rename that slot or its guarded parent while the native helper waits.
An administrative parent rename still follows the retained working directory.
Original permissions return after actual helper exit and confirmed unmount.
Permission writes verify their effective mode instead of trusting chmod success
on a filesystem that might ignore the requested bits.

The native command inherits the existing file lease using core's inherit_handle
API. It can therefore keep the slot reserved after daemon death. The control
worker waits for the actual lease owner without blocking configuration or the
coordinator. Real descendant fixtures survive owner SIGKILL both before and
after native unmount, keep a new mount request pending, and allow remount only
after their actual exit. Startup refreshes its mount snapshot after acquiring
the lease. A replaced lease or underlying directory cannot release an older
reservation. Host tests cover both identities and inherited-descriptor lifetime.

The longer crash fixture also found a dead-FUSE cache dependency: after two
seconds, inode getattr is no longer available. Unmount admission now compares
the saved kernel mount lifetime, boot and namespace without asking the dead
server for inode attributes. Payload provider identity validation is unchanged.
The fixture passes after explicitly expiring the root's one-second cache.

The legacy fixture caught a second teardown owner in fuser 0.18: after external
unmount, library bookkeeping could issue another fusermount invocation. The
production catalog helper now joins its request threads and exits the dedicated
process before the remaining BackgroundSession bookkeeping is dropped. The
daemon remains the sole native teardown owner. No library API or unsafe code was
added for partial ownership extraction; the helper-only entrypoint documents
its process-exit contract.

A missing legacy reservation or an unconfirmed Prepared record refuses native
unmount and retains the catalog boundary. Native tests verify the view remains
readable, no native teardown command is admitted, and explicit external unmount
followed by retry clears the boundary and restores recorded permissions. This is
a conservative migration/recovery outcome, not proof that every interrupted
mount-setup boundary automatically cleans up. Creating a reservation upgrades
the local registry to version 8 so older daemons/helpers refuse to ignore it.
The schema preservation test now includes versions 1 through 8.

Evidence is under
`.fitness/evidence/nov28-catalog-target-replacement/enforced-{owner,admin,legacy,replacement,stopped}/`.
All selected runs finish successfully without timeouts. The original failing
scoped-gate and confirmed-regression evidence remains intact. The earlier
controls-expired run demonstrates the stale-cache failure; the earlier legacy
run exposes the redundant library teardown. The first stopped-target run had no
writable RAM location for its ordinary UID; the guest now supplies a private
owned tmpfs and the real stopped-FUSE scenario passes.

The initial architecture comparison found four new clone groups and three
functions above CCN 15. Persistent proof capture and paired parent reservation/
restoration now have explicit responsibilities, duplicate journal construction
was removed, and focused test fixtures share setup/helper launch. The refined
comparison returns to 4,482 clone groups and 145 cycles, with average complexity
3.53 to 3.54 and maximum unchanged at 274. Work::unmount remains CCN 16 (formerly
10) for required live/recovered reservation, no-op and retirement states; no
new duplicate group remains. The raw report still classifies this necessary
control-flow increase and reordered unrelated cycle observations as regression.
Items 6.8 and the overall goal remain partial for their other provider/alias and
completion gates.

All 326 enabled backend tests pass against the final reservation code (184
explicit fixtures ignored). The five enforced guest reports above were checked
for success, no timeout and guest exit 0. Scoped Clippy passes with the existing
chunks-exact lint exception; changed Rust formatting, shell syntax and diff
checks pass. The helper lifecycle and reservation changes are separate commits.
Upstream main advanced to 81c8bef6 during these checks; integration follows this
checkpoint rather than treating the earlier main revision as current.


## Rebase onto main 81c8bef6 after catalog reservation fixes

All 257 feature commits replay onto main 81c8bef6. The only conflict was in the
older egui-port commit's sorting test. The current-main POI/Radiacode/GPX/GeoJSON
superset test is retained. The saved range-diff identifies only that commit as
changed; every other patch matches its previous version. Drive backend sources,
portable-drive documentation and the catalog VM wrapper compare byte-for-byte
with the saved pre-rebase branch. The backup ref is
backup/portable-drive-services-20261128-reservations. Existing stashes were not
applied, dropped or rewritten. The rebased helper and reservation commits are
d915e295 and b5e78c64.

Current locked desktop dependencies use egui/eframe 0.37.0; clip-drives still uses
fuser 0.18.0. The eight upstream commits did not change Cargo manifests or the
lockfile. The file manager, daemon and clipctl pass cargo check --all-targets.
The actual library harness passes all 16 drive UI tests and the single merged
sorting test. Initial binary-harness runs executed zero tests and are excluded
from acceptance evidence.

The rebased backend passes all 326 enabled tests, with 184 explicit fixtures
ignored. The first post-rebase run omitted the custom target directory's RAM
helper override: 325 passed and the managed-view test failed because the helper
was absent from that profile. The exact failing test passes with the packaged
helper, and the full configured rerun passes. This was a fixture configuration
failure; production checks were not weakened or skipped. Scoped Clippy passes
with the existing chunks-exact exception. Evidence logs are
`.fitness/evidence/nov28-catalog-reservations/post-rebase-*`.

The freshly rebuilt rebased helper and test executable also pass the native
ordinary-user control/crash suite and target-replacement regression. Their
rebased-owner and rebased-replacement guest reports under the earlier catalog
replacement evidence directory both show success, no timeout and guest exit 0.
The five enforced pre-rebase scenarios remain the broader native evidence for
the unchanged drive implementation.

The post-rebase architecture comparison observes 4,480 clone groups, 145 cycles,
average complexity 3.54 and maximum 274. Compared with the pre-reservation
baseline, total complexity includes both the necessary new control states and
the upstream Geography/GPS/POI additions. Work::unmount remains CCN 16 as described
above. No further implementation structure changed in the rebase. New upstream
Globe/GPS and POI consumers belong in the still-open background-consumer inventory
under 6.3; this integration check does not declare their complete no-index matrix
verified. The goal and other Partial audit rows remain open.


## Globe metadata source retirement after the latest-main integration

The photo-location scanner introduced on main uses the same guarded header
reader and bounded metadata pool as masonry headers. Two new host tests exercise
that integration with a real generated geotagged JPEG. The first warms the
persistent metadata cache and observes the expected coordinates, withdraws the
published source context, and proves that neither current selections nor a new
scan republishes those cached coordinates. An ordinary-file header read remains
available, and returning to an ordinary browsing context recovers the location.
This tests source retirement without treating no-index as a general file-opening
prohibition.

The second test seeds the real scanner, admits a deliberately held worker, then
calls FileManager::refresh_search_policy(false) through an active recursive
query. The production policy-loss path removes the pending location request and
sets its cancellation token. The held worker still returns a location afterward.
A sentinel on its single-worker executor proves its delivery wrapper has exited
before the view is inspected. The retired result does not reappear, and the
withdrawn generation's new scan remains empty. This is an actual policy-loss
handoff rather than direct mutation of private Search sources.

Core now owns the shared generated JPEG/EXIF fixture behind its explicit
test-support feature. Its original signed-coordinate/invalid-reference test uses
the same writer as the file-manager tests. There is one EXIF byte construction
implementation, no cross-crate unit-module inclusion, and no change to runtime
header probing or the Globe scanner. File manager declares the fixture feature
as a dev dependency rather than relying on another studio's transitive feature.

Source review of the new folder-POI action finds a distinct boundary: it is
explicitly invoked for the current ordinary folder, and its menu rejects system
folders, pending navigation and every result-source context. That action is not
an automatic recursive indexer. Its broader GUI/provider matrix is not declared
complete by this review. Offline/relocated rule aliases, legacy device-only
policies and the other consumer checks under 6.2/6.3 remain open.

Evidence is under `.fitness/evidence/nov28-photo-policy/`. Both location tests,
both core header tests and all 16 drive UI tests pass. Generated rustdoc builds,
and its rendered fixture signature, reference semantics and error section were
checked. Scoped formatting and diff checks pass. Core's strict Clippy check
passes with the existing chunks-exact exception. File manager's strict
all-target check reports 14 existing lints across 11 untouched source files;
none points at the changed files. Each diagnostic file compares unchanged with
checkpoint 4c0b7843; clippy-existing-paths.json records those checks. The broader
Clippy gate therefore remains unfinished rather than being reported green.

Architecture comparison retains 4,480 clone groups and 145 cycles. Average/max
complexity is 3.53/274; the added fixture/tests account for twelve total complexity
points. No new hotspot or clone group is introduced. The raw regression result
flags existing shared manifest declaration blocks and a reordered cycle in the
unchanged video_workload_benchmark.py. No metric-only restructuring was added.
The goal and the Partial audit rows remain active.

The final cache-specific rerun uses an owned XDG_CACHE_HOME under that evidence
directory. Both the Globe test and core's cancellation test assert that the
expected header was persisted before testing retirement/cancellation. The
shared test-support inspector uses core's existing cache address and does not
probe the source or authorize content access. Both core tests and both Globe
tests pass with this explicit cache precondition. Rustdoc for the inspector was
also generated and checked. Final file-manager Clippy still reports the same
14 diagnostics in the same 11 unchanged files. No full-application lint success
or broader alias-matrix completion is claimed.

## File-manager strict lint gate after the dependency rebase

The file manager now passes its no-dependency, all-target Clippy invocation with
`-D warnings`, without the earlier command-line chunks-exact exception. This is
a package-scoped result, not a workspace-wide Clippy claim. The five additional
constant-width slice warnings exposed by removing that exception use
`as_chunks::<N>().0.iter()`. The existing exact-size validation remains, and
unconsumed trailing bytes are treated the same as with chunks_exact.

Three Geography paint helpers no longer accept redundant inputs: city labels
and the scale badge use their existing painter's font layout, and elevation
profile painting derives the selected feature, selection and preferences from
the owning Viewer. The single-use map_badge_text adapter is removed. The tile
preparation and solar-body paint functions retain explicit domain inputs with
two documented, function-scoped argument-count expectations rather than new
single-use argument structures. Nested conditions, boolean priority and a
needless reference are simplified without changing their order of evaluation.
Timeline tests follow the production items, and the context-menu fixture sets
its initial state in its initializer.

ViewerSession retains the boxes already supplied by the loader for Geography
and Text. Its System Inspector is boxed as well. Compiler diagnostics before
these changes reported the largest inline payloads as Geography at least 4,544
bytes, Text at least 2,688 bytes and System at least 2,160 bytes. Removing these
outliers resolves the large-enum lint without changing session lifecycle or
viewer dispatch. No unsafe implementation or GPU resource representation is
changed; the existing texture-cache field only receives a private type alias.

Evidence is under `.fitness/evidence/nov28-files-lint/`. Strict Clippy passes;
66 Geography tests pass with nine existing ignored fixtures, all 38 viewer
tests pass, and the selected two-file comparison context-menu test passes.
Changed Rust formatting and git diff checks pass. These checks do not replace
the remaining drive recovery, alias, pressure and UI acceptance matrices.

Architecture comparison against nov28-before-files-lint-cleanup reports seven
fewer lines and one fewer function, unchanged total complexity 145,814, maximum
274, 4,480 clone groups and 145 cycles. The rounded average changes from 3.53
to 3.54 after deleting a simple helper. Its raw REGRESSION classification flags
clones in touched files and reordered unrelated Python cycles. Examination of
all sixteen baseline clone groups touching modified files finds fourteen with
entirely unchanged source spans. Only the two pre-existing Loaded/ViewerSession
enum declaration groups intersect the payload-boxing changes. These are
parallel data declarations, not duplicated algorithms introduced by this
cleanup. baseline-clone-checks.json records the source-span checks. No metric-
only restructuring was added to suppress these reports. The measured benefit
is deletion of the redundant helper and reduced inline session storage; broader
architecture acceptance remains open with the goal.

## Offline policy edits and partition relocation across daemon restarts

A new service test saves a rule through the current device selector, stops the
daemon with the partition absent, and starts it offline. It changes the rule
through a normalized partition-relative address containing a non-UTF-8 folder
name, then restarts again after moving the source directory. The returned
partition has a different device node and mount path; an unrelated partition
reuses the old device node and directory. The original rule is recovered through
the new selector, remains one durable stable-ID record and publishes the new
exclusion path. The unrelated partition's rule lookup returns no override.
Both fixture files retain their bytes. This exercises persistent service routing
and does not claim that conservative retained exclusions immediately allow a
reused old directory, or that a host directory fixture proves native filesystem
case equivalence. Legacy device-only rules are not silently rebound by this test.

The targeted recovery test and all sixteen enabled policy tests pass; six native
or subprocess-only fixtures retain their explicit ignore requirements. The
backend also passes strict no-dependency all-target Clippy with -D warnings and
no command-line lint exception. Evidence logs are in the nov28-files-lint
directory. Scoped formatting and diff checks pass. Architecture comparison
retains 4,480 clone groups and 145 cycles; the single new test adds three total
complexity points and no new clone group or hotspot. The earlier touched-block
and unrelated-cycle raw classification remains as described above. The broader
6.2/6.3 filesystem alias and legacy policy review gates remain open.

The full configured backend library suite subsequently passes all 327 enabled
tests, with 184 explicit native/child fixtures ignored, in 113.54 seconds.
The run supplies the packaged fuse2fs RAM helper and current catalog helper
paths for this custom target directory; it does not omit their dependent test.
See drives-tests.log in the same evidence directory. This verifies the enabled
backend suite after the added offline/relocation test, not the outstanding native
capability or UI matrices.


## Native offline spelling edits after an actual filesystem remount

The existing native editor regression now stops the service, removes the drive
from its inventory, restarts offline and saves two independently spelled rules.
It then unmounts the actual owned loop volume and mounts it at another directory
using the original filesystem type and lossless superblock options. After the
service restarts it waits for the new exclusion publication before any direct
folder lookup. This prevents a timing-dependent startup assertion and avoids
warming the target's directory-entry cache before policy observation. Live
lookup preserves the combined exclusions when the kernel recognizes aliases;
an explicit save consolidates only verified equivalent names. Case-sensitive
filesystems keep the three independent rule addresses. Restoration of the
original mount remains a required assertion.

Final-source guest runs under
`.fitness/evidence/nov28-native-policy-relocation-verified-default/` pass on
FAT32, exFAT and default NTFS3. The separate verified-kernel-ntfs run passes on
the 7.3.6 kernel's ntfs driver. The first final-source attempt inspected an
asynchronous startup publication too early on NTFS3; the test now waits using
the existing bounded service waiter. The verified runs are the acceptance
evidence for that corrected test.

The nocase run fails, rather than silently relaxing its restoration assertion.
On both installed CachyOS kernels (6.18.65 and 7.3.6), a cold alternate-spelling
O_PATH lookup after remount returns ENOENT and the NTFS3 driver marks the volume
dirty. Its next ordinary mount is refused. An exact-spelling lookup first can
mask the problem. The failure reproduces with only mount/mkdir and Python's
os.open(O_PATH), without the daemon, application libraries or payload reads.
The tracked vm_ntfs3_case_lookup.sh control enforces the disposable guest marker
and distinct boot identity and never forces or repairs a mount. Both final
standalone control reports record failure, with no timeout, under the
control-lts-final and control-new-final evidence directories. The verified-nocase
application run likewise records failure. Earlier warm-name policy checks do
not establish safe cold/remount behavior for this mode. This is an unresolved
compatibility issue; no acceptance row is closed by those failed runs.

The user documentation and VM guide describe the limitation and reproduction.
Temporary phase tracing and direct-policy probes were removed. Backend strict
no-dependency all-target Clippy passes, all sixteen enabled policy tests pass
with six explicit fixture-only ignores, changed Rust formatting passes and the
new shell script passes sh -n. The architecture comparison retains 4,480 clone
groups, 145 cycles, average 3.54 and maximum 274; the extended test adds three
complexity points. Its raw REGRESSION flags reordered cycles in unchanged
Python sources, with no new clone group or hotspot. The analyzer does not
include the shell control in its source-file count. Source policy behavior and
protection against cross-mount lookups were not weakened to mask the driver
failure. Goal work and the compatibility gates remain active.


## Backup pruning binds partition selectors before acceptance

A new regression first failed because an accepted PruneBackups envelope retained
its raw /dev selector. The old start_prune path resolved it on the coordinator
when execution began. A node reused while queued could therefore select a
different partition's backup history, and a slow inventory could occupy the
coordinator. The fix generalizes the existing policy-binding stage to pruning.
It resolves device aliases before recording acceptance, with neither the SQLite
write transaction nor the admission/cancellation mutex held. The serialized
original request still supplies the durable replay fingerprint. Offline stable
IDs need no inventory. Device aliases with ambiguous persistent IDs fail before
creating an operation.

Discovery now owns the shared persistent_id resolver formerly private to rules.
Admission owns the shared bind stage; rule address normalization and alias
observation retain their existing owners. Both unused coordinator selector
helpers are deleted. start_prune uses its already-bound selector and refuses an
unexpected unbound device path instead of making a fresh inventory request.
The existing bulk worker still owns backup retirement and provider leases.

The destructive regression creates two real backup histories, intercepts an
accepted prune, replaces the selected device observation, and resumes execution.
It proves that only the original partition's old version is removed; both current
versions and the replacement's old version survive. Pending/completed retries
and restart replay retain the original operation. A genuinely new request may
then deliberately prune the replacement partition's history. A second test
prunes by stable ID with an unavailable inventory and rejects an ambiguous
live device alias without adding an operation. The existing held-inventory
policy test now checks both policy and prune requests through the shared binding
stage, proving independent controls and SQLite write admission remain available.
No parallel selector test harness was added.

The first full backend run passes all 329 enabled tests with 184 explicit fixture
ignores. That run preceded final consolidation into the shared bind stage; the
final-source run is recorded separately. Scoped Clippy passed before consolidation
and is repeated against the final source. Evidence is under
`.fitness/evidence/nov28-prune-binding/`, including before.log for the original
failing regression. This checkpoint does not claim that measurement itself was
synchronous: its SQL/catalog walk already uses a retained worker. Its initial
state-root pin remains on the coordinator, and the user guide now names that
remaining scope precisely.

Final architecture comparison retains 4,480 clone groups and 145 cycles, with
average 3.54 and maximum 274. Total complexity grows by nine points including
the new recovery cases, necessary binding/refusal branches and probe diagnostics. Consolidation
removes the preliminary admission-hotspot increase; no new hotspot is reported.
The raw classification flags old clones in service.rs and reordered unrelated
Python cycles. All eleven baseline clone spans in the touched service.rs remain
unchanged, as recorded in clone-source-checks.json; its only edit deletes the
obsolete inventory wrapper. No clone group or second selector pipeline was added.
The goal remains active with the previously recorded compatibility and acceptance
gates.


The final-source backend rerun passes all 329 enabled tests with 184 explicit
fixture ignores in 116.57 seconds. An earlier final-source run passed 328 tests
but the existing paginated policy subprocess probe received no valid policy
snapshot. That probe subsequently passes both alone and in the complete rerun.
Its cause is not established. The probe now reports the saved snapshot size and
stored/current mount signatures on that failure; successful execution adds no
extra observation. No policy validation or assertion was relaxed, and the earlier
failure is retained in final-backend-tests.log rather than called fixed.
The successful full rerun is diagnostic-backend-tests.log.

The actual pruning regression also passes once each with native FAT32, exFAT and
NTFS3 sources. Its native-sources report records a successful guest with no
timeout and three successful filesystem results; each selected library invocation
executes one test. Backup destinations in that run are guest tmpfs. This is source-
filesystem coverage for selector binding and preserved backup histories, not a
new Btrfs-destination or authorization claim. Fetching main confirms origin/main
and local main remain at 81c8bef6; no further rebase is needed at this checkpoint.


## Requirement-level closure and truthful conflict notifications

Current source review and targeted native evidence prove the explicit obligations
under 1.4, 2.3, 2.4 and 2.5. The other numbered requirements retain their acceptance
work above.

For **1.4**, Store initializes a versioned SQLite registry with FULL synchronous
WAL commits. The registry holds operations, raw-path baselines and scan rows,
conflicts, pending paths, confirmed effects, RAM/export state and backup records.
Entry keeps source time fields and inode observations separately from its content
hash. Root staging flushes the file before installation, flushes the installed
inode and parent before returning, and only then publishes the durable effect.
Sync completion transfers staging ownership to a receipt, then commits the common
baseline and original job's confirmed counters together. Receipt replay claims
records transactionally, retaining completed effects through interruption. Backup
publication seals and checksums a flushed manifest before publishing its version
and current pointer. The last full backend run at ad56deab passes all 329 enabled
tests, including schema 1–8 migration, raw baseline bytes, failed receipt commits,
completed-copy cancellation, backup completion across restart and killed-worker
recovery. These cover the stated storage/durability obligations; they do not close
the separate coordinator or full acceptance gates.

For **2.3**, reconciliation checks each source's cache capability at execution.
FAT, exFAT, NTFS, arbitrary FUSE and unknown filesystems cannot reuse full-scan
fingerprints. Eligible cached rows compare complete revisions, with portable
provenance additionally bound to enrollment, root birth identity, mount lifetime
and generation. Full-scan reuse in the coordinator also requires complete watch
coverage. The host preserved-size/mtime test and poisoned-cache controls pass;
the new native run proves fresh hashing and refused promotion on coarse sources.
No timestamp or inode alone selects an equal-content result.

For **2.4**, native same-size/same-time edits retain both variants on both sides,
leave occupied preferred/hash-suffixed names intact and remain idempotent. The
interrupted-variant and confirmed-copy-receipt cases retain provenance, originals
and completed effects through retry. Source review confirms conflict preservation
writes the selected variant paths, while unresolved records remain in paginated
status. File manager was incorrectly announcing complete preservation for an
incomplete record. The new controller test first reproduces that false notice.
The fix announces incomplete preservation honestly, then announces completion once
when the same unresolved conflict becomes complete. Bounded notification-history
cleanup retains both observed states; repeated polls and resolved conflicts do
not repeat the notices. All seventeen drive UI tests pass with this change.

For **2.5**, both trees must have complete coverage before full reconciliation
can apply new deletions. Baselines and successful enumeration distinguish a true
removal from unavailable, failed or excluded coverage. Default restoration,
explicit opt-in and delete-versus-edit preservation have host and native checks.
Recorded quarantines restore unconfirmed removals before a new comparison, with
confirmed earlier effects retained. The current native crash case checks both
directions and the host incomplete-tree and cancellation tests retain user data.

Evidence is under `.fitness/evidence/nov28-requirement-audit/`. native-core-sync
runs eight selected library tests on each of FAT32, exFAT and NTFS3 (24 passing
test invocations); the baseline test includes all 24 direction/initial-state/fault
combinations per filesystem. Its report records success, no timeout and guest
exit 0. Source volumes are disposable guest loops and destinations are ordinary
guest storage. This is not a new Btrfs allocation or desktop authorization claim.
The file manager passes strict no-dependency all-target Clippy, and the root
cargo fmt --check passes. Earlier formatting failures came from the additional
vendor-dependency scope of --all. The full workspace test/Clippy gate remains open.

Architecture comparison retains 4,480 clone groups and 145 cycles, with average
3.54 and maximum 274. The new notification state and its test add four complexity
points. No new hotspot is reported. The raw REGRESSION names two pre-existing
clone spans in the touched test file and reordered unrelated Python cycles;
both baseline spans are byte-for-byte unchanged after line relocation, recorded
in clone-checks.json. The test uses the existing status handoff and notice set;
no second notification service, worker or persistent state format is added.


## Cold alias enrollment and pre-creation refusal checkpoint

The native admission fixture now cold-remounts the owned source with its observed
filesystem and lossless mount options before each root-open ordering. It verifies
case-equivalent paths where supported, retained scopes after root retirement,
missing destinations, bind aliases and an unrelated same-filesystem control.
Actual backup review and sync enrollment refuse recursion without changing the
original marker or registering a pair. The fixture requires working alternate
lookup on folding filesystems; it cannot silently treat a failed nocase lookup
as a case-sensitive pass.

Extending this fixture to a missing destination exposed a real failure on
FAT32, exFAT and NTFS3: enrollment refused the overlap only after creating the
destination inside its source. Enrollment now applies the existing separation
rule to its captured planned scope before creating directories, then retains
all post-creation root/storage and identity validation. The enabled regression
also refuses multi-component missing destinations, and verifies that a valid
same-filesystem sibling destination is still created and synchronized.

Evidence is under `.fitness/evidence/nov28-native-overlap/`. The `missing-before`
run records the directory-creation regression on all three default source
formats. Final-source `final-default` and `final-kernel-ntfs` reports each show
success, no timeout and QEMU exit zero. They run the new admission fixture and
the existing policy relocation fixture: two tests on each of FAT32, exFAT,
default NTFS3 and the separate kernel NTFS driver. These results do not resolve
the independently reproduced NTFS3 nocase driver failure.

The production fix passes the full backend suite (330 passed, 185 opt-in tests
ignored). After consolidating the test-only whole-volume mount observation and
mount command shared by both native fixtures, the final enrollment group passes
8 tests with 2 opt-in tests ignored, and strict backend all-target Clippy passes.
Root formatting also passes. No production code changed during that fixture
consolidation.

Against `nov28-before-native-overlap-admission`, architecture measurement adds
182 NLOC, five functions and 15 aggregate CCN; average/max CCN, clone groups
(4,480) and cycles (145) are unchanged. The measured enrollment preparation
function increases from CCN 15 to 16 because its required pre-creation fallible
validation adds one error path. The 42-line function retains a direct sequence
of admission, creation and revalidation; hiding the check in another wrapper
would not simplify it. The initially duplicated mount-observation fixture was
consolidated. Reported clone spans in `native_fs.rs` match unchanged pre-existing
bodies (`clone-source-checks.json`). The wider admission and provider matrices
remain open; the audit count remains 25 complete and 22 partial.


## Native FAT short-name scheduling checkpoint

A separate guest-only root test discovers a VFAT short-name alias by matching the
kernel-reported directory device/inode, after releasing the original root pin.
A missing multi-component destination through that alias remains symmetric
with the retained original scheduling scope. Planning creates no directories,
the original marker remains intact, and a different same-filesystem directory
remains disjoint. On the tested kernel, the resolved alias retains the long-name
coordinates, so this investigation does not justify changing the overlap rule.

`.fitness/evidence/nov28-short-alias-default/report.json` records success, no
timeout and QEMU exit zero. Only its FAT32 invocation exercises short names;
exFAT and NTFS3 explicitly report the scenario as inapplicable. The backend's
strict all-target Clippy passes. Against
`nov28-before-short-alias-scope`, the test adds 43 NLOC, one function and five
aggregate CCN, with unchanged maximum/average complexity, 4,480 clone groups
and 145 cycles. The reported six-line root/sync clone is the unchanged existing
atomic-copy test setup; the two Python cycle reports merely reverse existing
member order. No production behavior or requirement status changes here.


## Watch traversal-limit and permission recovery checkpoint

Four focused tests exercise actual directory trees at the watch registration
limits: depth 256, 8,192 entries and 16 MiB accounted path storage, plus an
unreadable directory under an unprivileged user. The bounded trees retain
incomplete coverage, keep another root's notifications live and do not request
continuous full comparisons. Removing the excess subtree and retrying at the
periodic boundary restores complete coverage and later nested notifications.
Permission restoration similarly requires the recovery boundary before nested
events become available. The coverage predicate that gates fingerprint reuse
stays false throughout the incomplete observations.

The initial entry-limit test incorrectly expected coverage to stay incomplete
after removing thousands of watched directories without draining events.
`nov28-watch-entry-overflow-confirmation.log` confirms a real `IN_Q_OVERFLOW`
during the later drain; the resulting rebuild correctly recovered coverage.
The final test drains owned removals in batches, keeping limit retry separate
from overflow recovery. No production logic changed. The shared test settle
watchdog is now 30 seconds to accommodate real 8,192-directory registration;
its termination conditions are unchanged.

`.fitness/evidence/nov28-watch-traversal-final-tests.log` records all four tests
passing, including the explicitly selected unprivileged permission case.
The wider watcher suite passes 8 tests with 4 opt-in tests ignored. Strict
backend all-target Clippy and root formatting pass; the permission case also
passes again after spelling its zero permission mode in octal for Clippy.
Against `nov28-before-watch-traversal-failures`, this adds 132 NLOC, five test
functions and 12 aggregate CCN, with no new hotspot or clone group. Average/max
complexity, duplication, 4,480 clone groups and 145 cycles are unchanged. The raw
cycle diagnostics reorder members in unchanged Python sources. Event loss
while reconciliation is active remains a separate acceptance target; item 2.7
remains partial.


## Current workspace strict lint checkpoint

The full locked workspace now passes `cargo clippy --workspace --all-targets --
-D warnings`, using the existing isolated target directory and offline cache.
`nov28-current-workspace-clippy-boxed-pdf.log` records terminal success for the
full command, including workbench and file manager, without a lint allowance.
Earlier logs retain each exposed diagnostic rather than counting partial
package checks as workspace acceptance.

Constant-width contour, lake and byte-bend loops now use typed slice chunks;
unused trailing elements and existing validation remain unchanged. Rendering
test pixel checks use the same chunk representation, with direct membership
checks where appropriate. The CLI clipboard restoration, PDF image interaction
and workbench map action use equivalent short-circuit condition chains. Image
comparison no longer borrows an already owned formatted label.

The enlarged PDF editor state is now boxed inside workbench's existing viewer
session enum, following its audio/image ownership pattern. All PDF construction
routes, startup/gallery queues, office conversion and fixture constructors retain
that owned state. Matching, ticking, accepted saves and close handling still use
the same session. No new controller, worker or persisted representation is added.

Against `nov28-before-workbench-viewer-storage` (captured after the initial
syntax-only lint updates), the viewer change removes one NLOC and adds no
function or aggregate CCN. Average/max complexity, duplication, 4,480 clone
groups and 145 cycles remain unchanged. All 61 baseline clone spans touching
modified sources map to unchanged bodies against the committed source;
`nov28-lint-clone-source-checks.json` records that check. The raw compare flags
those existing clones and a reordered cycle in unchanged Python code. This
checkpoint closes the strict workspace lint sub-gate, while final full workspace
tests and the other open feature acceptance rows remain required.

Affected-domain verification passes 55 core notebook/basemap tests (3 ignored),
7 byte-bend tests, 17 render/card tests and 121 PDF/comparison studio tests.
The first workbench filter selected zero tests and is not counted as acceptance.
After inspecting its inventory, the entire workbench library passes 195 tests
with 3 explicitly ignored cases, including startup/gallery routes, PDF dirty
close and accepted-write/viewer lifecycle checks. Root `cargo fmt --check` also
passes. Logs are `.fitness/evidence/nov28-lint-{core,ops,render,studios}-tests.log`,
`nov28-lint-workbench-all-tests.log` and `nov28-lint-fmt.log`.


## Kernel event loss during an active copy checkpoint

The existing separate-process daemon fixture now exercises overflow with an
ordinary copy held after 256 KiB of a 2 MiB file, in both portable-to-local and
local-to-portable directions. The parent verifies the original root watch, stops
only its owned daemon, and fills the real 64-event kernel queue before making
both-sided same-size/preserved-mtime edits, removing a baseline file, and adding
nested and one-sided files. The normal fallback interval remains one hour.

After resumption, the parent observes the new nested directory's actual inotify
registration by device/inode before releasing the staged copy. Its creation
events followed the overflowing noise, so this observation proves recovery while
the earlier worker is still held. Both parent and child verify that its output
is still unpublished. After release, the file completes, both sides recover the
union and default restoration, one unresolved conflict preserves both variants,
and a later nested edit is delivered promptly. The idle-overflow control still
passes through the same scenario. No explicit reconciliation request or file
manager participates.

The first runs failed in the new observer before overflow. Its userspace st_dev
comparison was invalid for nonzero-major devices: inotify fdinfo prints the
kernel superblock device representation. The observer now converts the observed
major/minor to that representation, retaining the exact inode/device match.
This agrees with the installed kernel's kdev_t definitions and the
[Linux 6.18 inotify fdinfo implementation](https://raw.githubusercontent.com/torvalds/linux/v6.18/fs/notify/fdinfo.c).
The initial failure logs remain as diagnostics, not as a product regression or
passing acceptance run.

Final reports `.fitness/evidence/nov28-active-copy-overflow-final-default/` and
`nov28-active-copy-overflow-final-kernel-ntfs/` record success, no timeout and
QEMU exit zero. Two parent tests pass on each of FAT32, exFAT, default NTFS3 and
the separate kernel NTFS driver: eight parent test invocations, covering eight
held-copy directions and four idle controls. The new observer records 20 actual
watch matches across those profiles. The ordinary backend passes 333 tests with
188 opt-in cases ignored. Only the ignored observer's device formatting changed
after that run; final native tests, strict backend all-target Clippy and root
formatting pass after the correction.

Architecture comparison against `nov28-before-active-copy-overflow` adds 111
NLOC, one test file, four functions and 15 aggregate CCN. Average/max complexity,
duplication, 4,480 clone groups and 145 cycles are unchanged, with no new hotspot
or clone. Raw cycle diagnostics reorder members in unchanged Python sources.
The fixture reuses the existing copy gate, owned process suspension/wait and
overflow scenario; it adds no production mechanism.

Item 2.7 is now complete: this evidence closes its active-worker gap alongside
the prior real queue-loss/quota/instance recovery, traversal limits/permission
checks, named-event routing and reconnect comparisons. Broader interruption,
RAM, provider, desktop and workspace acceptance rows retain their scope. The
ledger is now 26 complete and 21 partial.


## Device-only policy ownership and review checkpoint

The new regression reproduces acceptance of a persistent no-index rule for media
without either UUID (`nov28-legacy-rule-before.log`). Policy reads/admission now
share rule-owner binding with a UUID check for observed media, and reject known
device-only owner addresses, including offline saves. Execution repeats the
owner check so an older bound request cannot install a new device-only rule.
Normal device selectors still bind to the partition/filesystem identity.

Legacy exclusions remain in SQLite. They do not attach to a replacement volume
merely because its device node is reused. An index exclusion without persistent
ownership publishes the existing global exclusion until reviewed. A catalog
metadata exclusion prevents new captures whose coverage cannot be established;
catalog-only rules keep content indexing's separate permission. Explicit full
backups and enrolled synchronization continue and preserve the included bytes.
The raw rule representation, backup/catalog formats and source media remain
unchanged. No UUID or marker is written to a removable filesystem.

`DriveStatus` adds backward-compatible optional `index_policy_error` and
`policy_review` fields. The review returns one unresolved record even when its
row is outside ordinary status pagination. It updates from current local inputs
before delayed policy observation, so a failed publication cannot leave the UI
offering a deleted record. The latest publication error remains visible until a
successful publication clears it. The old isolated client-probe failure is not
assigned an inferred cause: its future failure diagnostic now also prints the
daemon's publication error after shutdown.

Drive Jobs announces an unresolved exclusion once, shows its scope and offers
**Remove obsolete rule**. The request carries the exact reviewed `DriveRule`;
removal compares it under a retained SQLite transaction and refuses changes.
It uses the existing idempotent operation and policy-publication machinery.
A confirmed removal remains reported if another rule prevents refresh. Other
failed publication results identify the rule update that was already saved,
including immediate publication-file installation failure.

The UI tells the person to set a replacement exclusion on the intended drive
before removing an obsolete one. The handoff test verifies the global hold stays
in place during that save, then the correctly bound subtree remains excluded
and a real catalog keeps its boundary without its descendant. Original source
bytes remain intact. The control has the reviewed record's UI identity: a status
refresh between pointer press and release cannot redirect removal. Long raw-byte
addresses are bounded visually and available in full on hover.

Final host verification passes 339 backend tests with 188 opt-in tests ignored;
the six new cases cover unidentified admission, paginated legacy review,
restart/replay, stale-record refusal, replacement-first handoff, publication-file
failure/recovery and explicit backup/sync inclusion. Core drive tests pass 16
with one opt-in case ignored. All 19 drive UI tests pass; the two new UI cases
include the refresh interleaving and a 255-byte non-UTF-8 address at narrow/wide
widths in both appearances. The frozen
backend executable's SHA-256 is unchanged across the native/host runs and the
independent frontend compilation.

The native default and kernel-NTFS reports under
`.fitness/evidence/nov28-legacy-rule-native-{default,kernel-ntfs}/` each record
success, no timeout and QEMU exit zero. Two tests run on every source profile:
cold policy editing/relocation with filesystem-UUID fallback, and catalog
exclusion without omitting full backup/sync data. All eight invocations pass on
FAT32, exFAT, default NTFS3 and kernel NTFS. These results do not cover the known
NTFS3 nocase failure. Workspace all-target Clippy with `-D warnings`, final
frontend Clippy, root formatting and generated core API documentation pass.
The rendered documentation contains both new status fields, the conditional
removal request and the owner-review predicate.

Architecture comparison with `nov28-before-legacy-rule-identities` adds 621
NLOC, one test file, 16 functions and 68 aggregate CCN. Average/max complexity,
duplication, 4,480 clone groups and 145 cycles remain unchanged, with no new
hotspot. An initially duplicated pagination fixture now shares its seeding
mechanism. Policy mutation and effect messages now live together in `rules`,
with one coordinator publication step. All 13 baseline clone spans touching
modified sources map to unchanged bodies (`nov28-legacy-rule-clone-source-checks.json`);
the raw compare also reorders a cycle in unchanged Python code. This checkpoint
closes the device-only-policy gap without closing the other item 6.2/6.3/6.4
acceptance work. The ledger remains 26 complete and 21 partial.


## Cold NTFS3 inode-validation diagnosis

The standalone owned-VM control now opens the exact stored spelling only after
both cold alternate-name probes fail. The final tracked script runs on both 6.18.65 and 7.3.6 in
`.fitness/evidence/nov28-ntfs3-source-review/verified-{0,1}/` record two ENOENT results,
then `STORED_SPELLING_AFTER_FAILURE_OK`, followed by the same dirty-volume mount
refusal. Both QEMU guests exited normally with failing test results and no timeout.
Shell syntax and diff-whitespace checks pass. No application source changed.
This narrows the failure beyond an absent or unreadable directory record; it
is not a passing compatibility result.

The versioned upstream 6.18.65 sources explain a matching failure path:
`cmp_fnames` honors nocase, `dir_search_u` passes the requested spelling to
`ntfs_iget5`, and a cold `ntfs_read_mft` checks that spelling against stored
non-DOS names with `ntfs_cmp_names_cpu(..., NULL, false)`. That comparison is
case-sensitive. A mismatch returns ENOENT, which `ntfs_iget5` turns into
`NTFS_DIRTY_ERROR`. A previously loaded inode skips the spelling check. Source
links and the limits of this inference are recorded in the VM guide; this was
not a traced build of the installed CachyOS module.

The compatibility disposition is to retain the explicit failed case and require
a corrected driver to pass the cold control, without priming directory entries,
forcing/repairing volumes or changing mount options behind the user. Ordinary
NTFS support remains covered by the independently passing default NTFS3,
kernel NTFS and userspace NTFS profiles. Items 6.2–6.4 remain Partial for their
other policy/redaction acceptance work. No feature requirement is closed merely
by documenting this driver limitation.


The architecture comparison still uses the pre-legacy-policy baseline and
reports that already reviewed checkpoint's delta (+621 NLOC, +16 functions,
unchanged 6.43% duplication and maximum CCN 274). Its flagged Rust spans and
Python cycle are outside this three-file documentation/control change; this
checkpoint changes no analyzer-counted application source. Main was fetched
again and remains 81c8bef6, already contained in the feature branch.


## No-index background-consumer inventory

The current source audit follows directory enumeration (`read_dir`, the shared
file inventory, recursive traversal and worker-reader dispatch), then follows
cache loads, extraction and UI publication in the ordinary-content consumers.
It also checks the daemon, workbench, studios and core for separate removable
content crawlers. System-interface inventories, local application cache cleanup,
explicit transfers/exports, recipe/plugin discovery and owned test fixtures are
not optional indexing of removable content.

| Consumer | Admission and traversal | Retained results and policy changes |
| --- | --- | --- |
| Search enrollment and incremental indexing | `clip-search/src/policy.rs` checks live drive policy in root/path/handle admission; `service/indexing.rs` rejects excluded enrollment. Directory requests in `reader.rs` validate the retained root/child before enumeration and filter entries before extraction. | Search workers observe `IndexPolicyRevision` and verify it before delivery. Host `search` policy refresh withdraws results and preview permissions and resumes the accepted query with a new observation. |
| On-demand name, regex and content search; lexical/filename fallback | `walk.rs` uses the same admitted roots and reader requests, including Here/Recursive/Indexed scopes. `eligible` uses `excluded_from_root`, which includes live drive policy. A filename-only fallback does not bypass admission. | `Worker::search` retains and checks the policy revision around on-demand and semantic result production. Cached candidate validation in `retrieval.rs` checks current policy. |
| Session answer/extraction columns | Answer reads use the shared search reader, source guards and accepted extraction plans. | `search/columns.rs::observe_index_policy` retires answers, plans, pending requests and derived sort values; policy loss does not preserve permission to preview old results. |
| Photo similarity, including recursive discovery | `gallery/similarity/scanner.rs` checks the root and each child before queuing/descending. Symlink entries are skipped. `index.rs` checks policy before using persistent embeddings and after initialization/computation; `siglip.rs` checks input admission. | `tick_drives` replaces the canvas on publication change. Feature-cache hits cannot re-admit an excluded source. |
| Image hash/similarity sorting | `search/image_order.rs::analyze` checks policy before accepting either a cached preview hash or a reader-generated hash, and again before returning it. | Policy refresh clears stored sort hashes and cancels pending requests while retaining worker admission until return. |
| Audio constellation discovery, classification and stored observations | `constellation/indexer.rs` checks each directory before enumeration, each child before queuing, and each audio source before analysis/reuse and publication. `db.rs::load_samples` filters both the requested root and loaded descendant records. | `invalidate_index_policy` retires the accepted folder generation; the background completion path rejects old generation results. Accepted exports retain their independent write ownership. |
| Shelf path/folder summaries | `shelf/preview.rs::file_preview` checks drive policy before directory enumeration or regular-file preview. This is distinct from explicitly collected captured bytes. | `Shelf::invalidate_index_policy` clears previews and their readers while preserving collected groups and accepted sends. |
| Globe location metadata from search results | `gallery/jobs.rs::read_header` uses `PreviewContext::read`, including cached metadata. A result-bound context requires the published `SourceGuard`; withdrawn results cannot read cached GPS as a replacement for source permission. | Context changes retire location jobs and displayed metadata; late delivery cannot restore withdrawn coordinates. Ordinary browsing retains its independent direct-preview context. |

The scope distinction matters: ordinary folder listings/tree expansion, address
completion, visible photo/media strips, Inspector and direct file/studio opens
remain browsing. Folder/archive hover cards are bounded views of a selected
container, not recursive enrollment or a persistent optional content index.
These paths retain their ordinary-content/source guards; adding drive indexing
checks to all generic file reads would incorrectly prevent opening an excluded
individual file and would also risk omitting it from explicit copies/backups.
Drive sync baselines, full backups and explicit catalog capture have their own
accepted rules and do not inherit content-index exclusions.

Fresh runs against the unchanged final-source file-manager test executable
`clip_file_manager-329c31a9fa322f10` pass **25 policy-filtered tests** and **four
recursive photo traversal tests**, with no failure or ignore. Logs are in
`.fitness/evidence/nov28-index-consumer-inventory/`. The policy group includes
photo discovery and persistent-cache rejection, audio discovery/cache filtering,
Shelf summaries and accepted sends, answer/sort retirement, Globe late-delivery
retirement, search refresh and drive-policy publication replacement/loss. Some
of the 25 selected tests concern system classification rather than drive policy;
the total is not presented as 25 independent removable-drive scenarios. No Cargo
build ran alongside the unrelated workspace build observed in another worktree.

This closes the consumer-inventory subtask, not all of 6.3. The native alias
checks recorded earlier prove the shared policy resolver, but are not a substitute
for running every consumer through an actual daemon-published policy transition
on each required alias/remount path. Those end-to-end checks and 6.4 saved-catalog
redaction remain open. This checkpoint adds no application mechanism and changes
no application source or persisted format.


## Storage-maintenance state-root admission

Reviewing the catalog-redaction retry path found `Cleanup::start` opening the
metadata-state root before submitting its retained task. This was real filesystem
work on the drive coordinator. The new host regression failed before the fix
because the missing-root error escaped synchronously. A separate bounded native
fixture stopped its owned FUSE server: admission failed its two-second caller
watchdog before the fix. Both failure logs are retained under
`.fitness/evidence/nov28-maintenance-root-{before.log,native-before/}`; neither
failure was a VM timeout.

`Cleanup::start` now captures only the state pathname before dispatch. The same
existing `write_task` opens and validates the root inside the retained bulk
worker, checks shutdown cancellation before and after preparation, then runs the
existing recovery operation. Failed/cancelled preparation keeps the durable
maintenance record available for retry. No extra pool, scheduling abstraction,
on-disk schema or helper protocol is introduced. The coordinator's existing
shutdown drain still waits for `Cleanup::busy()` to clear after actual return.

Final-source stopped-FUSE fixtures pass on both installed kernels, 6.18.65 and
7.3.6, under `nov28-maintenance-root-native-after-{0,1}`. They verify admission
returns while an actual FUSE request is blocked on `maint-root-test`, cancellation
cannot retire that task, a second worker completes independent work, and release
allows the original task to retire while its unresolved intent remains. They
exercise the real scheduler directly with a local registry and the stopped state
root; they do not claim that arbitrary SQLite operations on an unavailable state
filesystem are nonblocking. Both VM reports show success, no timeout and QEMU
exit zero. The two host maintenance unit tests pass, root `cargo fmt --check`
passes, and clip-drives all-target strict Clippy passes without allowances.

Architecture comparison against `nov28-before-maintenance-root-worker` records
+108 NLOC and two test functions, unchanged duplication and maximum complexity,
and no new clone group or hotspot. Its raw REGRESSION lists three unchanged
Python dependency cycles in reordered member order; the corresponding source
files are identical to the baseline commit. The ordinary metadata measurement
path still opens its root on the coordinator and remains an explicit follow-up
under 1.5. Offline/remount redaction and the broader acceptance rows stay open.


The complete final-source backend test run passes **340 tests**, with **189
explicit fixture-only ignores**, zero failures and no filter (140.44 seconds).
`nov28-maintenance-root-backend.log` records the result. The native regression
above was run explicitly despite its host-suite ignore. No full-workspace test
claim is made for this checkpoint.


## Metadata-measurement root preparation

`Owner::start_background` previously called `Root::open(&self.state)` on the
coordinator before launching `MeasureStorage`. It now captures the path and
checks cancellation and opens the root in the same existing retained bulk task
that performs the measurement. The measurement's own cancellation/deadline,
ordinary-file admission and retained-root/database replacement checks remain in
place. The existing job completion path records preparation errors just as it
records measurement errors. There is no new wrapper, pool, API or stored format.

A live source breakpoint at `service/background.rs:110` stopped an ordinary
accepted measurement immediately before the directory open. The selected thread
was **drive-backup-0** and the stack was `Owner::start_background`'s dispatched
closure under `write_task`'s unwind guard. The separate coordinator thread was
still present. Continuing produced the expected completed metadata report; the
fixture test passed and the debugger-owned process exited normally. Evidence is
in `.fitness/evidence/nov28-measurement-root-debug/session.log`. The installed DAP
CLI rejected the supplied test arguments before launching a session, so the same
inspection used already-installed GDB instead; no debugger was installed or left
running.

All **seven** current storage tests pass with the explicit budget fixture enabled
(32.64 seconds, zero failures/ignores): separate sync-baseline accounting despite
excluded/offline media, raw-byte accounting and paginated optional catalogs,
responsive cancellation during a real SQL read, catalog file-type/link refusal,
database/working-file alias refusal, retained-root replacement refusal and the
actual 30-second SQL measurement limit. The initial measurement-name filter also
passed its three enabled checks, with the budget fixture intentionally ignored
there and subsequently run in the complete storage group. Logs are under
`.fitness/evidence/nov28-measurement-root-*`.

The architecture comparison against `nov28-before-measurement-root-worker` shows
four fewer NLOC, unchanged function count, duplication and maximum complexity,
with no new clone or hotspot. The raw REGRESSION again reports reordered members
of unchanged Python cycles; none of those source files changed. The focused
state-root admission follow-up is closed. Item 1.5 retains its other concrete
admission/lifetime acceptance work; this debugger observation does not claim a
complete stopped-filesystem matrix or a new full-workspace test run.


Root `cargo fmt --check`, diff-whitespace checks and clip-drives all-target
strict Clippy with `-D warnings` pass for the final source, without lint
allowances. The changed application source is confined to the existing
measurement-dispatch branch.


## Live RAM helper loss and requirement-level RAM closure

The new `guest_ram::helper_loss` fixture terminates the RAM filesystem helper
while its daemon stays live, with an externally opened file whose write has
returned but which has not been closed or explicitly fsynced. The disposable
VM marker and boot guard apply before any fixture setup. The test enumerates
only children of its own process threads, captures a pidfd before checking the
unique session `fsname` argument, and signals that retained lifetime. It neither
signals arbitrary process numbers nor adds a test-control hook to production.
The existing paused-copy, native RAM quota, wait/status, export and sync owners
are reused.

Both final-source runs pass on 6.18.65 and 7.3.6 in
`.fitness/evidence/nov28-live-ram-helper-loss-native-{0,1}/`, with one actual
selected test in each guest, no timeout and QEMU exit zero. They establish:

- Unconfirmed discard is refused while the dirty session and pair remain.
- Unexpected helper exit withdraws browsing, retains the identified tmpfs image
  and leaves the prior media-flush confirmation unchanged.
- A different pair continues automatic synchronization with the same daemon.
- **Save RAM copy elsewhere** recovers the same view while the portable source
  is absent and exports the acknowledged open-file bytes and earlier dirty data.
  Export records its own successful destination without advancing media flush.
- The old open descriptor reports a failed write after helper loss; it cannot
  write into the recovered view. New opens permit continued offline edits.
- A distinct portable edit on return produces the exact `.local`/`.portable`
  variants on both sides; the new offline file also reaches the portable tree.
  The conflict remains visible in persistent status until reviewed.
- Confirmed discard succeeds only after all assertions and retires its session,
  pair and pending-path metadata.

This is additional acceptance evidence, not a production fix. Root formatting,
diff-whitespace checks and all-target strict backend Clippy pass. A failed first
compile referenced a nonexistent fixture `RamBacking.image` field; the final
fixture instead uses the existing guarded `ram::open` to check the retained
backing identity/capacity. No runtime failure was hidden or assertion weakened.
The architecture comparison against `nov28-before-live-ram-helper-loss` adds
142 NLOC, two test functions and one test module, with unchanged duplication and
maximum complexity, and no new clone/hotspot. Its raw REGRESSION lists reordered
unchanged Python cycles, whose files match the baseline source.

Rows **3.5, 3.6 and 3.7 are now Complete against their actual plan requirements**.
This is based on the existing native full/read-only/writeback failure and USB
removal/replug receipts, the inspected explicit eject/flush/export/discard paths,
and this new live-helper-loss case together with the earlier daemon-crash,
quota/inode/memory and configuration-reload fixtures. The older generic phrases
“broader interrupted-I/O matrices” and “broader discard cases” did not identify a
missing behavior in those numbered requirements. They are replaced with the
specific contracts those fixtures prove. This does not close the separate 7.1
unconfirmed-effect checks, 7.6 scale/pressure reporting, UI acceptance or any
other open plan row. No guarantee is made for an unacknowledged write or for
RAM data surviving reboot/tmpfs loss. The ledger is now **29 Complete / 18
Partial**; the overall goal remains active.


## Unidentified image-control origins and missing loop owners

The current-boot/legacy recovery review found a real gap in `Intent::check_retry`.
It refused an absent recorded loop owner at StartingLoop, Mounting and Retiring,
but omitted LoopOwned and Ready. A new explicit retry could therefore reach the
authority callback and rebind the journal origin at those two phases even though
its supposed loop mapping was not recorded. The expanded regression fails on
that exact path before the fix: the current-boot unidentified LoopOwned case
reaches the counted native-admission callback. Evidence is retained in
`.fitness/evidence/nov28-uncertain-image-owner-before.log`.

The existing guard now includes LoopOwned and Ready. Refusal occurs before
native admission, preserves the original phase/origin and retains the indexing
hold. No new abstraction, journal field, migration or helper protocol is added.
The existing test was expanded rather than duplicated: it covers the prior-boot
unidentified case plus all five effect-bearing phases for current-boot
unidentified and absent legacy origins (**11 cases**). It asserts neither mount
nor unmount authority is called, the original intent and backup header remain
identical, image bytes remain identical, and the published root exclusion stays
active through daemon restart and the refused explicit retry. The common test
counter now observes both mount and unmount callbacks.

The complete current image-control test group passes **eight enabled tests**
with three explicit fixture-only ignores. It includes held authority,
cancellation/actual-exit shutdown, changing input/ownership, policy publication,
receipt faults and pre-effect recovery. Final-source native partial-cleanup runs
under `nov28-uncertain-image-owner-native-{0,1}` additionally pass on FAT32,
exFAT and NTFS3 with ordinary and Btrfs destinations: **six selected test
invocations / 30 cleanup cases**. Each format covers a verified legacy attachment,
unmount-record and retired-record faults, a live raw reader, and a reused loop
number. Both guest reports record success, no timeout and QEMU exit zero.
Thus the stronger missing-owner guard does not block correctly recorded native
mapping recovery. These fixtures use only disposable guest partitions and
private guest authority services.

Root formatting, diff-whitespace checks and all-target strict clip-drives Clippy
pass without allowances. Architecture comparison against
`nov28-before-uncertain-image-owner` adds 45 NLOC, no function/file, no new clone
group or hotspot, and leaves duplication and maximum complexity unchanged. Its
two flagged test clone pairs already exist in the baseline: all four source
spans still match exactly, recorded in
`nov28-uncertain-image-owner-clone-review.json`. Reported Python cycle changes
only reorder members in unchanged source files.

Row **5.6 is Complete** against the accepted image-provider requirement, combining
the previously verified explicit read-only UDisks loop/provider lifecycle,
metadata-only catalog listing and stale/unavailable errors, source/destination
recursion guards, and the now-verified missing-owner/legacy outcomes. Concurrent
catalog-provider lifetime and alias acceptance remains under 6.8 rather than an
undefined extra condition on this row. The ledger is now **30 Complete / 17
Partial**; the overall goal remains active. No new full-workspace test result is
claimed by this checkpoint.


## Reviewed read-only file collection through the private desktop

The accepted file-backup review now has end-to-end desktop evidence for its
read-only option. The new `--read-only-backup-only` scenario reuses the existing
native partition IPC fixture, backup menu/review, private Niri runner and
process-scoped terminal PolicyKit agent. It selects **Temporarily mount read-only
for collection** through the real widget and submits the reviewed request from
Files. The operation must be titled `Back up files read-only` and record
`file_mode=ReadOnly`, rather than silently using a live collection.

The first native dark run passed. Final-source verified dark and light runs then
passed **16 observations each**, including the real PAM challenge, dismissal and
approval. Dismissal publishes no file backup and retains the readable writable
source. Approval records the verified collection mount and successful
restoration, publishes exact payload bytes and a checksum-matching SQLite
manifest, and confirms both the captured source's read-only flag and the durable
read-only consistency statement. The restored source file remains readable and the mount reports writable
access. A separate final-source image-authorization compatibility run passes
**14 observations**, preserving its dismissal and approved byte-verified image
behavior after the common helper changes. Every guest report records success,
no timeout and QEMU exit zero. These UI runs select the owned FAT32 partition;
the wrapper's explicit exFAT/NTFS skips are not counted as successful UI cases.

Evidence is under `.fitness/evidence/nov28-read-only-desktop/`, including the
three verified reports, extracted observations and screenshots. Visual review of
the final light selected-review and dark completion screenshots confirms the
checkbox, consistency explanation, action and terminal success are readable.
The initial dark selected-review screenshot was also inspected. Credentials are
generated and used only inside the guest; only prompt/result screenshots and
ordinary fixture logs are exported.

Before these runs, the current Files binary, drive helper and fixture were
rebuilt successfully with the current locked dependencies and test-support
feature. Python compilation/module imports, all affected shell syntax checks,
CLI parsing for the main acceptance script and diff-whitespace checks pass. The
installed-session script's host `--help` attempt correctly stopped at its
existing guest/UID guard; its module import was checked without bypassing that
guard. No Rust application source changed in this checkpoint.

Architecture review first found duplicate password/window and guest policy setup.
The final change shares password entry/completion in the existing authorizer,
lets the terminal helper own its floating-window rule, and lets the guarded
`vm_authority_prompt.sh` own the existing unmount/restoration policies for USB,
installed-session and desktop fixtures. It generalizes the existing backup-menu
selector rather than introducing another menu implementation. Final comparison
against `nov28-before-read-only-desktop` adds 59 NLOC and one scenario function,
with no added clone group, no new function complexity hotspot and unchanged
maximum complexity. Raw cycle changes reorder unchanged Python members. The
existing centralized observation/key helpers gain the new scenario's calls
(scores +13/+2); this is expected reuse for the required interaction, not another
input/capture mechanism. The unrelated `output` finding's score decreases.

Rows **4.1 and 4.3 are Complete** against the accepted plan: lazy/cancellable
selection, pinned reviewed output roots and overlap refusal already have direct
host/native evidence in `backup_review`, bulk preparation and cold-alias tests;
metadata/hard-link fidelity, bounded live-source retries, native read-only
admission/restoration and interrupted collection already have their recorded
backend/native fixtures. This new UI run closes the remaining concrete desktop
selection/authorization gap. Undefined “broader failure/mount-option matrices”
are not an additional requirement on those rows. The explicitly unfinished
cross-cutting mutation, provider, scale/reporting and final delivery gates remain
open. The ledger is now **32 Complete / 15 Partial**; the overall goal remains
active, with no new full-workspace test claim at this checkpoint.


## Direct FUSE mounts preserve catalog recognition

The fresh dark/light root-guest redaction runs reproduced a missing
`Not catalogued` boundary and an ordinary permission error. The existing
real-FUSE inventory regression independently failed before the patch: listing
opened one TypeScript payload instead of zero. Inspection of packaged fuser
0.18.0 showed its direct Linux mount path always passes `fuse` as the type,
while the fusermount path preserves the configured subtype. Core correctly
requires `fuse.clip-catalog` and the UUID-qualified source before accepting
catalog metadata.

The workspace now patches fuser 0.18.0 locally. Only the direct-mount subtype
selection changes; source-name precedence is preserved and subtype selection
is shared with that existing source fallback. The vendored license, upstream
sources and `LOCAL_PATCH.md` retain provenance. Catalog recognition stays
strict, and native teardown keeps its existing sole owner rather than adding
a second AutoUnmount owner.

The integration regression now asserts the exact observed mount type and
source before checking excluded-boundary labels, pinned/ordinary errors and
zero payload opens. The original failure is retained under
`.fitness/evidence/nov28-root-catalog-subtype-before/`; the final-source run
under `nov28-root-catalog-subtype-final/` passes its actual test, with QEMU exit
zero and no timeout. All 340 enabled backend tests pass, with 191 explicit
fixture ignores. Root formatting and strict backend all-target Clippy pass;
the vendored library emits five pre-existing unused wire-structure warnings.
The rebuilt desktop flow is being checked separately; no desktop completion
is inferred from the native test.

Architecture comparison against `nov28-before-catalog-redaction-remount`
reports +12,886 NLOC, +662 functions and +97 clone groups, with unchanged
maximum CCN and dependency-cycle count. These reported new hotspots/clones
are imported upstream fuser implementation/examples; the only source change
from the packaged crate is `src/mnt/fuse_pure.rs` (plus its release note).
The application changes introduce no clone group or excessive-CCN function.
The new redaction test's two unmount checkpoints now independently verify
absence from inventory and restoration of the original destination mount
identity. The broader completion ledger remains open.


## Offline redaction after real remounts and reused source paths

The new ignored native fixture captures both current and legacy metadata,
actually unmounts the owned source, installs an unrelated tree at its former
address, and remounts the filesystem elsewhere. Both uncertain alias intents
remain pending with an explicit error; the newer filesystem lifetime cannot
supply captured name-resolution authority. Exact saved-name cleanup succeeds
with the source unmounted. The test verifies the excluded boundary and removed
descendants, retires the returning view again, and verifies explicit whole-root
cleanup clears the remaining metadata and uncertain intents. Capture dates and
both the real source payload and the unrelated path occupant are preserved.
It restores the guest mount even when an assertion fails.

Final-source native reports `nov28-redaction-remount-final-lts/` and
`nov28-redaction-remount-final-ntfs-loaded/` pass on FAT32, exFAT, default NTFS3
and the separate kernel NTFS driver. The first NTFS retry omitted the runner's
module-loading option and failed before the test with unknown filesystem;
that attempt is retained and is not counted as acceptance.

Fresh desktop reports under
`.fitness/evidence/nov28-catalog-subtype-ui-notice/` pass in dark and light,
with 19 and 20 actual observations respectively. Both show Not catalogued in
the row and its preview explanation, defer cleanup while a real file reader
holds the snapshot, remove descendant rows after release, retain capture dates,
disclose the unavailable-source alias error and clear it through explicit
whole-root exclusion. The screenshots were inspected. Source and file-backup
payload equality is checked by the scenario, not inferred from OCR. The guarded
VM desktop wrapper now selects this existing scenario and exports its catalog
screenshots, reports and logs for review.

The harness explicitly dismisses the completed setup notice before opening the
folder menu. Earlier reruns caught the menu disappearing when the notice dock
expired; a subsequent click could activate the underlying folder preview. Those
failed artifacts remain under `nov28-catalog-subtype-ui-final/` and
`nov28-catalog-subtype-ui-hover/`. This separate transient-layout/menu issue
remains a concrete item under 7.5; it is not claimed fixed by subtype handling
or by notice dismissal.

The final architecture comparison adds one NLOC to the preceding checkpoint
(+12,887 total against the same baseline), with the same imported-fuser clone
and complexity findings and no new application clone/hotspot. Backend tests,
formatting, strict scoped Clippy, shell syntax and Python compilation pass as
recorded above. No new workspace-wide result is claimed.

Row **6.4 is Complete** against its explicit accepted requirements. Consumer
alias coverage and provider-transition checks belong to 6.3/6.8 and remain open;
they are not additional redaction requirements. The ledger is now **33 Complete
/ 14 Partial**. The goal remains active.


The same final-source real-FUSE inventory test also passes as guest UID 65534
through fusermount3, under `nov28-unprivileged-catalog-subtype-account/`.
The initial bare-account attempts did not reach catalog assertions: one lacked
a writable temporary directory and the next lacked a passwd entry. The passing
run uses the existing guest authority bootstrap for account setup and the
owned writable fixture directory; no host permissions or accounts changed.
Both direct-root and ordinary-user mount paths now have actual test evidence.


## Folder menus survive status-dock expiration

The concrete menu failure recorded above now has a deterministic reproduction.
The original headless test opens the actual folder policy context menu, removes
the conditional bottom status panel and fails because `file_row` acquires a
different automatic widget ID. Its failed log is
`.fitness/evidence/nov28-notice-menu-before-lib.log`. This explains why the
following click could activate an ordinary folder preview after the menu had
disappeared.

Ordinary and media rows now reserve their existing layout rectangle and use a
persistent, UI-scoped path key for interaction. Both representations use the
same key, preserving a file's menu identity through preceding preview changes
as well as dock removal. Layout, row geometry and action dispatch otherwise
follow the existing mechanisms. The regression now uses egui_kittest rather
than another private click/shape-text interpreter: it opens the actual menu,
removes the dock, checks stable identity, clicks Catalog / indexing policy and
verifies the policy action was delivered without a folder-open action.

All 24 affected UI module tests pass. Strict file-manager all-target Clippy,
root formatting, Python compilation and diff whitespace checks pass. The first
strict-lint attempt correctly rejected an unused mutable test closure; the
final harness removes that closure. The desktop production binary was rebuilt
and frozen throughout its guest runs.

The catalog-redaction acceptance scenario no longer dismisses the setup notice
before opening the folder menu. Fresh dark/light root-guest runs under
`.fitness/evidence/nov28-notice-menu-desktop/` pass with 18 observations each,
no timeout and QEMU exit zero. They include the originally failing
menu interaction followed by reader retention, redacted boundaries, pending
offline-alias errors, explicit whole-root cleanup and source restoration. Both
runs needed one extra menu-target observation while the sidebar settled;
that is not an extra acceptance case. Screenshots and reports remain available.
This closes the specific transient-layout/menu defect under 7.5, without
claiming the other acceptance rows complete.

Architecture comparison against `nov28-before-notice-menu-retention` adds 80
NLOC and one test function. Maximum/average complexity, clone-group count and
dependency-cycle count do not increase. Its modified-file duplicate warnings
refer to unchanged baseline fragments: the nine-line Dismiss-caption lookup
and six-line preview-hover fixture already occur in the saved baseline, while
`ui/list.rs` changes only the existing media-row call argument. The final test
uses the existing harness and adds no clone group or complexity hotspot.
The overall ledger remains **33 Complete / 14 Partial**.


## Requirement-level filename and metadata closure

Row 2.6 was rechecked against its enumerated requirements, rather than an
undefined set of additional mount-option combinations:

- Case-insensitive collisions compare stored directory names and preserve both
  originals; full and named passes continue independent paths. Native FAT32 and
  exFAT assert refusal, while NTFS/Btrfs profiles preserve representable spellings.
- Coarse FAT dates and preserved size/mtime never prove content equality. The
  existing shared fingerprint and native same-timestamp conflict checks cover
  this, independently of catalog-provider timestamp precision under 6.7.
- Reserved/trailing/stream-address filenames are either installed with their
  exact literal spelling or refused while retaining originals. The existing
  final CP932 and Unicode-escape reports preserve valid VFAT raw spellings.
- File/directory conflicts and unrepresentable links retain originals and report
  incomplete work; supported NTFS links verify exact target bytes before and
  after installation. Late destinations and rewritten stages remain protected.
- FAT32-incompatible large local files are refused before payload reads, with
  both originals and unrelated completed copies retained.
- The existing Files-backup manifest owner retains raw source attributes and
  typed per-field omissions, including coerced mode/ownership/time and missing
  attributes. This fulfills useful metadata preservation without introducing a
  second archive owner in content synchronization. User documentation now
  states exactly which metadata sync requests on copies, which attribute-only
  changes it does not propagate, and where the archival fidelity report lives.

Fresh final-source native evidence is
`.fitness/evidence/nov28-sync-compatibility-fidelity-final/`: eleven actual
selected tests pass on each of FAT32, exFAT and NTFS3 (33 total), including
manifest values/omissions, case/alias conflicts, unrepresentable names/links
and oversized FAT32 files. It records no timeout and QEMU exit zero. The
previous final NTFS3/kernel-NTFS/ntfs-3g link-publication reports and the
rewritten-link, CP932 and Unicode-escape reports were inspected and also record
success. Their artifact names are retained in the preceding filename/link
checkpoints. Backend algorithms have not changed since those native runs;
the recent source changes concern catalog mount typing and desktop row IDs.

The original request/accepted plan does not require every possible mount option
to be accepted or every metadata field to survive a filesystem that cannot
represent it. Explicit refusal and disclosed fidelity remain part of the
contract. The independently reproduced NTFS3 nocase kernel failure remains a
separate compatibility disposition under the policy/provider checks; it is not
claimed fixed or tested safe by these default-NTFS3 results.

Row **2.6 is Complete**. This documentation/evidence reconciliation introduces
no Rust behavior change. The ledger is now **34 Complete / 13 Partial**; the
other policy, lifetime and delivery requirements remain open.


## Full desktop workflow in the owned guest

The existing private desktop wrapper now selects the complete portable-drive
scenario as `workflow`. The UI fixture uses owned directories and real FUSE;
separate native matrices prove filesystem behavior and UDisks authorization.
The wrapper supplies a verified 512 MiB tmpfs and the existing packaged fuse2fs
helper to its isolated cached build. The original run stopped at the disabled
RAM action because that build profile had no sibling drive-tools bundle. The
directory fixture explicitly sets ram_min_available to zero: the earlier
available-memory explanation was premature, and no production threshold was
changed. Correct guest setup then completed RAM creation and online writeback.

One shared artifact-export loop now retains all original-size screenshots and
terminal logs while omitting upscaled OCR intermediates. The scenario also saves
its actual daemon status before teardown, including on failure, and exports
cleanup errors rather than losing them with the guest. Shell syntax, Python
compilation and diff whitespace checks pass.

The full light run at
`.fitness/evidence/nov28-full-drive-desktop-ready/light-observations/vfat-light/`
passes all 56 observations and has no cleanup error. It checks RAM writeback,
union enrollment, lazy/cancellable backup review and verified collection,
independent catalog/index exclusions, RAM browsing after removal, read-only
catalog access through the backup, excluded-boundary navigation, both conflict
variants on both sides after reconnect, and the conflict notification/Jobs view.
The test verifies actual file bytes and catalog SQLite rows as well as rendered
controls. The guest exited normally without timing out.

The dark runs exposed capture assumptions: expanded previews can put readme.txt
below the viewport, and full-window OCR can skip dark text on a selected cyan
sidebar card. The retained screenshots show successful RAM navigation and both
visible labels after scrolling. A focused crop of that same screenshot reads the
actual `(offline)` label. The helper now uses the existing bounded scroll tool
and a focused sidebar capture. Catalog boundary and readable-file assertions
also use separate visible portions, preserving every original assertion rather
than requiring three expanded rows to fit at once. A fresh dark run under
`nov28-full-drive-desktop-dark-visible-final/` is active; **7.5 remains Partial**
until its terminal result is inspected. Earlier failed reports remain retained.

The complete current workspace passes locked/offline strict all-target Clippy
with `-D warnings`, without an allowance (26.71 seconds), recorded in
`nov28-notice-menu-workspace-clippy.log`. This is a new workspace lint result,
not a new workspace test result. Final architecture comparison against
`nov28-before-notice-menu-retention` adds 93 NLOC and one test function, with
unchanged clone groups, average/maximum CCN and dependency-cycle count. Raw
modified-file clone and reordered-cycle warnings refer to unchanged baseline
fragments already reviewed above. Both local main and freshly fetched
origin/main remain 81c8bef6, included in the feature branch. Stashes are untouched.
The ledger remains **34 Complete / 13 Partial**.


## Completed dark desktop acceptance

The terminal report at
`.fitness/evidence/nov28-full-drive-desktop-dark-completed/dark-guest/report.json`
records success, no timeout and QEMU exit zero. Its extracted dark report passes
58 observations. Actual daemon status records completed conflict preservation;
the scenario verifies both variant bytes on both sides and teardown reports no
cleanup error. The offline RAM and conflict-review screenshots were inspected.
The conflict check now waits for completed preservation before checking variant
files, rather than treating creation of the conflict record as completion.
Together with the 56-observation light run, this closes item 7.5. These desktop
fixtures use owned directories and real FUSE; native filesystem and UDisks
acceptance remain separate evidence. The ledger is **35 Complete / 12 Partial**.

## Native daemon policy through three background consumers

The file-manager policy fixture can now submit actual typed Rule requests to
an owned drive-service process and wait for the retained operation to finish.
It does not write the publisher's registry itself. The mode requires the
owned-guest marker, a different boot ID and local /work state/socket/source
paths. Initial readiness checks both publication existence and admission of the
fixture root: an initial fail-closed publication is not usable readiness.
Canonicalized temporary subdirectories are translated against the advertised
source as well as the selected alias. Caches stay on local guest storage.

`.fitness/evidence/nov28-native-published-consumers-admitted/report.json`
records success, no timeout and QEMU exit zero. All **33** consumer/alias cases
pass: 12 on FAT32, 12 on exFAT and nine on default NTFS3. Each includes actual
index=false and index=true transitions through the daemon. Literal, symlink,
bind and supported case aliases cover Shelf folder-summary suppression with
explicit reads retained, cached image-sort hash admission and pending-result
retirement, and audio discovery/persistent-observation/cache rejection and
re-enabling. Default NTFS3's three unavailable case aliases are explicit skips,
not passes. This uses native filesystems with an injected owned-directory drive
inventory, not UDisks discovery.

The earlier audio failure expected an error for an absent path after clearing
the specific rule. Real managed-root policy conservatively excludes unknown
candidate metadata, unlike the old empty-policy unit fixture. The probe now
uses an existing regular file: exclusion skips access, and allowing it restores
the expected directory-type error. Existing missing-path rejection remains
covered. Image-sort fixture files now live below the selected native root;
previously that test ignored it. The diagnostic rerun passed every image-sort
alias; the earlier transient initial-admission failure remains retained, and
readiness now checks actual admission rather than merely a decoded publication.

All 26 host policy-filtered tests pass, with no failures or ignores. Scoped
all-target strict Clippy, root formatting, shell syntax and whitespace checks
pass. Architecture comparison against nov28-before-native-policy-consumers
adds 146 NLOC and six functions, with unchanged average/max CCN, duplication
percentage and cycle count. One new seven-line clone is the explicit owned-VM
boot/marker guard also used privately in clip-drives; retaining this check
avoids a new application dependency on the drive runtime or an unrelated core
API solely for this test. Other reported modified-file clones are unchanged
fixture/decoder fragments. A repeated diagnostic assertion was removed.

Items 6.2/6.3 remain Partial: other consumers and remount transitions still need
their own end-to-end evidence. The ledger remains 35 Complete / 12 Partial.

## Native photo discovery and feature-cache consumers

The same actual-daemon policy matrix now includes recursive photo discovery and
persistent photo-feature admission. Feature SQLite files live in local guest
storage. The scanner fixture attempts its interior symlinks and explicitly
reports only EPERM/EOPNOTSUPP in the owned native mode; other errors and ordinary
host failures still fail the test. Outer symlink aliases remain exercised on all
three filesystems, independent of whether the source can store symlinks.

The terminal report at
`.fitness/evidence/nov28-native-published-photo-consumers/report.json` records
success, no timeout and QEMU exit zero. **55** cases pass across five consumers:
20 FAT32, 20 exFAT and 15 default NTFS3. Five unsupported NTFS3 case aliases are
reported separately. Photo cases verify excluded subtree omission, independent
visible discovery, re-enabled discovery, cached-feature rejection before
inference initialization, policy change during initialization, and rejection of
already-computed features before persistence. The scanner's unsupported interior
symlinks are disclosed rather than counted as supported native link behavior.

All four host drive-no-index tests pass without ignores. Root formatting,
whitespace/shell checks and strict file-manager all-target Clippy pass.
Architecture comparison against nov28-before-native-photo-consumers adds 12
NLOC, no functions or clone groups, with unchanged average/max complexity and
cycle count. Raw cycle warnings reorder the same unchanged Python/vendor
members; those sources are absent from this diff. Items 6.2/6.3 remain Partial
for the remaining search/extraction/result consumers and remount coverage.

## Native search reader inventory and extraction

The owned native matrix now dispatches the ordinary desktop executable's real
`--internal-file-search-reader` entrypoint, using the existing typed protocol and
bounded CommandRequest. No test calls the disposable helper entrypoint in the
test process. The probe is ignored outside explicit owned-guest selection and
checks the VM/state/socket guards before any work.

The terminal report at
`.fitness/evidence/nov28-native-published-search-consumers/report.json` records
success, no timeout and QEMU exit zero. **66** cases pass: 24 FAT32, 24 exFAT and
18 default NTFS3, with six unavailable NTFS3 case aliases reported separately.
The new reader probe accounts for 11 cases. It captures the admitted root
spelling, then checks filename inventory, subtree enrollment, header reads,
text extraction, observed-file verification and fingerprints before exclusion,
during exclusion and after enabling. The independent visible sibling remains
listed, excluded directories disappear before traversal, and retained source
requests cannot read the excluded payload. Positive phases verify actual header
bytes, extracted marker text and a present digest. Ordinary explicit byte reads
continue to work during exclusion.

Host policy selection passes 26 tests, with this one explicitly owned-guest
probe ignored on the host and executed successfully in each native case. Strict
file-manager all-target Clippy, root formatting, shell syntax and whitespace
checks pass. Architecture comparison against nov28-before-native-search-consumers
adds 102 NLOC and one test function; clone groups, average/max complexity and
cycle count are unchanged. Its duplicate guard already exists in that baseline,
and raw cycle findings reorder unchanged vendor/Python members.

This directly covers the common guarded inventory and payload boundaries used
by filename fallback, on-demand content search, extraction columns and
result-bound previews. The existing consumer inventory traces those callers and
their cache/result-retirement tests separately; this run is not an end-to-end
search/coordinator or Globe UI run. Items 6.2/6.3 retain their remaining consumer
composition/remount checks.

The next concrete coordinator issue under 1.5 is confirmed by source inspection:
`Owner::execute(DiscardRam)` calls `discard_ram` synchronously. Legacy sessions
scan the tree there, and image-backed sessions drop Mounted there; its destructor
can wait five seconds for the owned child, then run unmount. This work must move
to retained worker ownership, including helper retirement and recorded results.
Status reads are independently served, but other coordinator work can be delayed.

## Retained RAM discard and late cancellation

RAM discard now enters the existing RAM action admission and worker slot rather
than executing filesystem validation, tree scans and helper destruction on the
coordinator. Its pending owner retains the drive and root claims through actual
worker delivery. Setup, recovery and export continue sharing that same bound;
there is no new pool. A failure before retirement returns the owned helper for
adoption. Shutdown drains the accepted worker before releasing the singleton.

The worker rechecks the captured session identity before effects, records its
running operation and marks the view unavailable before teardown. That status
says discard is in progress, not that helper exit has already been confirmed.
Image-backed and legacy-directory validation remain separate. Completed
filesystem removal atomically retires the pair/session/pending metadata. A
cancellation after retirement begins does not overwrite completed removal with
a cancelled result. Existing early cancellation and explicit-confirmation checks
remain; unsuccessful preparation retains the backing and its reviewable state.

The new owned-guest probe stops only the session's identified helper through a
pidfd and confirms its stopped state through waitid without reaping it. It then
requests discard, proves configuration and another pair's sync remain live,
requests cancellation, verifies shutdown retains ownership, resumes the helper,
and checks complete operation status plus absent RAM/backing/pair metadata.
Against the previous implementation, the same test fails its two-second
configuration bound and takes 5.50 seconds:
`.fitness/evidence/nov28-retained-discard-before-reproduction/guest/`.
The reproduction restores all working sources in a finally block; it does not
use a stash or alter branch history.

On the final implementation, the probe passes on both installed kernels
(6.18.65 and 7.3.6), with test durations 0.69/0.70 seconds. Reports are under
`nov28-retained-discard-final-lts/` and `nov28-retained-discard-final-current/`.
`nov28-retained-discard-final-access/` also passes the existing held recovery,
stopped-FUSE export, cancellation, shutdown, orphan and uncertain-policy startup
suite. All three reports show success, no timeout and QEMU exit zero.

All 340 ordinary backend tests pass, with 192 explicit integration fixtures
ignored. The first run's sole failure was the cached profile's missing sibling
RAM helper; supplying the existing packaged helper makes the full suite pass.
Strict full-workspace all-target Clippy with -D warnings passes without an
allowance. The initial large enum was corrected by boxing its access payload.
Root formatting and whitespace checks pass.

Final architecture review introduces no clone groups or dependency cycles.
The duplicate admission guard was removed by routing discard through the
existing RAM admission path. Separating the two backing representations and
actual delivery from reconciliation validation removes the prior discard/poll
hotspots. The one reported +1 change (start_ram_access 15 to 16) is the actual
new dispatch branch after shared admission; replacing it with another admission
path would duplicate the lifetime policy. Other modified-file clones are
unchanged baseline fragments, and raw cycle findings reorder unchanged members.
Item 1.5 remains Partial for the other owner/mount-control paths and remaining
acceptance checks; the ledger remains 35 Complete / 12 Partial.

The final progress-status wording also passes a fresh native discard run at
`nov28-retained-discard-final-status/` and strict full-workspace Clippy at
`nov28-retained-discard-status-workspace-clippy.log`. Formatting and whitespace
checks pass after that wording change.

## Exited RAM helper retirement remains owned off the coordinator

The coordinator previously removed an exited RAM helper directly from its map.
Although the server had exited, Mounted's destructor still ran fusermount and
could wait ten seconds on the coordinator. A new owned-guest fixture gates that
actual unmount executable. Before the fix, configuration fails its two-second
bound; the inner probe takes 10.51 seconds and the wrapper 10.54 seconds.
Evidence is retained at `.fitness/evidence/nov28-ram-retirement-before/`.

Exited helpers now use the existing retained startup/recovery worker and pending
owner. When that RAM slot is occupied, the already-exited helper stays owned in
the map; its unavailable view is marked promptly, without repeatedly rewriting
the same session record. Cleanup cannot be cancelled away, shutdown drains its
actual completion, and the pending drive identity prevents conflicting RAM work
from overtaking cleanup. No pool, queue or background thread was added. Successful
cleanup requests a fresh mount/status observation. Contents and the last media
flush acknowledgement remain distinct from helper retirement.

The final fixture passes on both installed kernels:
`nov28-ram-retirement-final-lts/` (1.18 seconds) and
`nov28-ram-retirement-final-current/` (1.20 seconds). During the held unmount,
configuration and an independent pair's real sync remain live; the unavailable
session keeps its earlier flush acknowledgement. A conflicting flush remains
unfinished and shutdown cancels it while retaining cleanup ownership. After
release, restart recovers the backing and verifies the acknowledged RAM bytes.
`nov28-ram-retirement-final-loss/` also passes live-helper-loss recovery, offline
export and reconnect conflict preservation; `nov28-ram-retirement-final-discard/`
passes late-cancellation discard ownership. Every report records success, no
timeout and QEMU exit zero.

The existing held recovery/export/startup fixture also passes at
`nov28-ram-retirement-recovery-after/`. Its e2fsck gate and the new fusermount gate
now share a test-only owned executable wrapper and release guard. The three RAM
helper fixtures share their paused-session/independent-pair setup. The initial
needless-borrow Clippy diagnostic was corrected; no lint allowance was added.
All 340 ordinary backend tests pass, with 194 explicit integration fixtures
ignored. Strict full-workspace all-target Clippy, root formatting and whitespace
checks pass. Architecture comparison adds 95 NLOC and five functions, without
new clone groups, increased average/max complexity or dependency-cycle count.
Raw clone warnings touch unchanged recovery/test fragments; raw cycle warnings
reorder unchanged Python/vendor members.

This closes the concrete exited-helper blocking path under 1.5. It does not
claim closure of the other acceptance rows: the ledger remains 35 Complete /
12 Partial, with final whole-workspace tests still due after feature work.

## Daemon-lifecycle acceptance closes 7.2

The accepted 7.2 gate names headless operation, mount-event loss, reconnection,
restarted operations, and conflicts awaiting a future UI session. The remaining
note about broader interruption states was not a concrete missing lifecycle
scenario; other fault boundaries remain tracked under their specific rows.
This review checks each named requirement rather than closing the gate from a
single broad green suite.

| Required lifecycle behavior | Inspected authoritative evidence |
| --- | --- |
| Operate without a file manager | The actual headless Service in daemon_sync_and_ram_survive_client_closure_and_media_removal syncs, copies to RAM, detaches, exports offline, restarts and reconnects without constructing a file-manager process. Fresh VM runs pass on both installed kernels. |
| Recover actual lost events | The inspected terminal reports and logs at nov28-active-copy-overflow-final-default and nov28-active-copy-overflow-final-kernel-ntfs pass active-copy and idle queue-overflow recovery on FAT32/exFAT/NTFS3/kernel NTFS, including union, conflicts, default restoration, actual new-directory watch registration and later prompt edits. No explicit Sync or file manager supplies recovery. |
| Reconnect changed device and mount lifetimes | Fresh nov28-lifecycle-reconnect passes actual GPT loop detachment/reattachment, changed device/disk sequence/mount directory, offline edits and ambiguous cloned-ID write suspension on all three source formats. |
| Detect a remount hidden between observations | Fresh nov28-lifecycle-remount passes all three formats with identical published Drive records, no inotify instance, different mount lifetime, and subsequent controlled inventory failure/recovery. |
| Retain restarted operation ownership/results | The latest 340-test backend report passes lost-operation ownership before/after restart, completed retry identity with a consumed review, published backup receipts after restart, and retained partition checkpoints without replaying mount authority. Those tests inspect persistent IDs, terminal results, bytes and absent unintended output. |
| Preserve conflicts for a future client | The extended headless fixture captures the complete, unresolved RAM conflict, gracefully restarts the daemon again, compares the full serialized conflict records, and verifies exact portable/local variant bytes on both sides. No GUI has existed during the scenario. |

The prior GPT reconnect report under /tmp is no longer present; it is not used
as the final proof here. The six new native invocations are preserved at
`.fitness/evidence/nov28-lifecycle-reconnect/` and
`.fitness/evidence/nov28-lifecycle-remount/`. Each report records all three
filesystem results as zero, success, no timeout and QEMU exit zero. They use a
frozen copy of the current backend test executable; its revision and source
path are recorded under nov28-lifecycle-native-frozen. This keeps self-executing
VM fixtures stable while the isolated conflict assertions are compiled.

The extended future-client scenario passes at
`nov28-lifecycle-future-review-lts/` (8.42 seconds) and
`nov28-lifecycle-future-review-current/` (8.23 seconds), both with success, no
timeout and QEMU exit zero. Strict backend all-target Clippy, root formatting
and whitespace checks pass. No production source behavior changed in this
checkpoint. Architecture comparison adds 26 test NLOC, no functions or clone
groups, with unchanged average/max complexity and cycle count. Raw modified-file
clones are unchanged test fragments; raw cycle diagnostics reorder unchanged
members. The ordinary backend report used here is
`nov28-ram-retirement-final-backend.log`; its unchanged production code passes
340 tests, with 194 explicit fixtures ignored.

Item **7.2 is Complete**. The ledger is **36 Complete / 11 Partial**. This does
not close the separate mutation, provider, native-interruption, scale-reporting
or final-workspace gates.
