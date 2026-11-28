#!/bin/sh
# Run the Files image workflow on the real UDisks service inside the drive guest.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"

if [ "${1:-}" = --run-case ]; then
    shift
    build=$1
    export TESSDATA_PREFIX=$2
    appearance=$3
    export HOME=/work FONTCONFIG_PATH=/usr/share/fontconfig OMP_THREAD_LIMIT=1
    filesystem=$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM
    scenario=--image-progress-only
    selected=${4:-}
    if [ "$selected" = authorization ]; then
        selected=vfat
        scenario=--image-authorization-only
    fi
    if [ "$selected" = read-only ]; then
        selected=vfat
        scenario=--read-only-backup-only
    fi
    if [ "$selected" = catalog-redaction ]; then
        selected=vfat
        scenario=--catalog-redaction-only
    fi
    if [ "$selected" = workflow ]; then
        selected=vfat
        scenario=
    fi
    if [ -n "$selected" ] && [ "$selected" != "$filesystem" ]; then
        echo "GUEST_IMAGE_DESKTOP_SKIPPED=$filesystem"
        exit 0
    fi
    if [ -z "$scenario" ]; then
        mount -t tmpfs -o size=512m,mode=1777 owned-desktop-ram /tmp
        export LITTLE_CLIP_RAM_FS_HELPER="$PWD/target/debug/drive-tools/fuse2fs"
    fi
    output="/work/ui-$filesystem"
    evidence="/work/image-evidence/$filesystem-$appearance"
    mkdir -p "$evidence"
    result=0
    if [ "$scenario" = --image-authorization-only ] || [ "$scenario" = --read-only-backup-only ]; then
        if [ "$scenario" = --read-only-backup-only ]; then
            export LITTLE_CLIP_DRIVE_TEST_UNMOUNT_AUTH=1
        fi
        . scripts/drive_tools/vm_authority_prompt.sh
        output=/work/auth/ui
        if [ "$scenario" = --read-only-backup-only ]; then
            printf 'verified read-only desktop collection\n' >/work/media/read-only-collection.txt

        fi
    fi
    set -- /usr/bin/python3 -u scripts/portable_drive_acceptance.py \
        --appearance "$appearance" --output-dir "$output" \
        --drive-build-dir "$build" --binary "$build/clip-file-manager"
    if [ -n "$scenario" ]; then set -- "$@" "$scenario"; fi
    if [ "$scenario" = --image-authorization-only ] || [ "$scenario" = --read-only-backup-only ]; then
        set -- /usr/bin/setpriv --reuid=1337 --regid=1337 --clear-groups "$@"
    fi
    echo "GUEST_IMAGE_DESKTOP_START=$filesystem:$appearance:$scenario"
    "$@" || result=$?
    for log in report.json files.log drive-fixture.log drive-status.json drive-cleanup-error.txt; do
        if [ -f "$output/$log" ]; then
            cp "$output/$log" "$evidence/"
        fi
    done
    for artifact in "$output"/*.png "$output"/*-terminal.log; do
        case "$artifact" in *-ocr.png) continue ;; esac
        if [ -f "$artifact" ]; then cp "$artifact" "$evidence/"; fi
    done
    if [ "$scenario" = --image-authorization-only ] || [ "$scenario" = --read-only-backup-only ]; then
        cp /work/auth-helper.log /work/authority/polkit.log "$evidence/"
    fi
    exit "$result"
fi

# Arguments: debug build directory, English tessdata directory, appearance, optional filesystem.
test "$#" -eq 3 || test "$#" -eq 4
case "${4:-}" in
    ""|vfat|exfat|ntfs3|authorization|read-only|catalog-redaction|workflow) ;;
    *) exit 2 ;;
esac
# The VM runner exposes its caller-owned evidence file as a virtio disk.
test -b /dev/vda
mkdir -p /work/image-evidence
result=0
/bin/sh scripts/drive_tools/vm_images.sh /bin/sh "$0" --run-case "$@" || result=$?
archive=/work/image-evidence.tar
/usr/bin/tar -C /work/image-evidence -cf "$archive" .
test "$(/usr/bin/stat -c %s "$archive")" -le "$(/usr/bin/blockdev --getsize64 /dev/vda)"
/usr/bin/dd if="$archive" of=/dev/vda conv=fsync status=none
exit "$result"
