#!/bin/sh
# Drive-service publications and consumer reads share only an owned guest namespace.
set -eu
test "${LITTLE_CLIP_DRIVE_VM:-}" = 1
test -f /work/.owned-vm-fixture
test "$(cat /proc/sys/kernel/random/boot_id)" != "$LITTLE_CLIP_HOST_BOOT_ID"
test "${LITTLE_CLIP_DRIVE_TEST_SOURCE_DIR:-}" = /work/media
test "$#" -eq 2
build=$1
test_binary=$2
fixture_pid=
bound_view=
cleanup() {
    if [ -n "$fixture_pid" ]; then
        owned_pid=$fixture_pid
        fixture_pid=
        kill -TERM "$owned_pid" 2>/dev/null || :
        wait "$owned_pid"
    fi
    if [ -n "$bound_view" ]; then
        /usr/bin/umount "$bound_view"
        bound_view=
    fi
}
trap 'cleanup || :' EXIT
for consumer in \
    file_manager::shelf::preview::tests::drive_no_index_policy_skips_folder_summaries_but_keeps_explicit_reads \
    file_manager::search::image_order::tests::no_index_policy_hides_cached_hashes_and_retires_pending_results \
    file_manager::constellation::indexer::tests::drive_no_index_policy_prunes_audio_discovery_and_cached_observations \
    file_manager::gallery::locations::tests::drive_policy_withdraws_cached_locations_and_allows_explicit_reads \
    file_manager::gallery::similarity::scanner::tests::drive_no_index_policy_prunes_photo_subtrees_before_discovery \
    file_manager::gallery::similarity::index::tests::drive_no_index_policy_rejects_cache_hits_and_changes_during_initialization \
    file_manager::tests::native_policy::daemon_policy_guards_search_inventory_and_extraction; do
for mode in literal symlink bind case; do
    state=$(/usr/bin/mktemp -d /work/consumer-policy.XXXXXX)
    source=/work/media/consumer-policy-$mode-$$
    mkdir "$source"
    mkdir -m 700 "$state/runtime"
    view=$source
    case "$mode" in
        symlink) view=$state/view; ln -s "$source" "$view" ;;
        bind)
            view=$state/view
            mkdir "$view"
            /usr/bin/mount --bind "$source" "$view"
            bound_view=$view
            ;;
        case)
            view=/work/media/$(basename "$source" | /usr/bin/tr '[:lower:]' '[:upper:]')
            if [ ! -d "$view" ]; then
                echo "NATIVE_CONSUMER_ALIAS_UNAVAILABLE=$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM:$mode"
                rmdir "$source" "$state/runtime" "$state"
                continue
            fi
            ;;
    esac
    export XDG_RUNTIME_DIR=$state/runtime
    export LITTLE_CLIP_DRIVE_STATE_DIR=$state/data
    export LITTLE_CLIP_INDEX_POLICY_TEST=$view
    export LITTLE_CLIP_POLICY_DAEMON_TEST=1
    export LITTLE_CLIP_POLICY_READER=$build/clip-file-manager
    "$build/examples/drive_fixture" "$state/data" "$source" >"$state/daemon.log" 2>&1 &
    fixture_pid=$!
    ready=0
    for attempt in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
        if [ -S "$XDG_RUNTIME_DIR/little-screen-clip.sock" ]; then ready=1; break; fi
        /usr/bin/sleep 0.1
    done
    test "$ready" = 1
    echo "NATIVE_CONSUMER_START=$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM:$mode:$consumer"
    result=0
    "$test_binary" --exact "$consumer" --include-ignored --nocapture --test-threads=1 >"$state/consumer.log" 2>&1 || result=$?
    cleanup
    cat "$state/consumer.log" "$state/daemon.log"
    test "$result" = 0
    /usr/bin/grep -q 'NATIVE_CONSUMER_POLICY.*index=false' "$state/consumer.log"
    /usr/bin/grep -q 'NATIVE_CONSUMER_POLICY.*index=true' "$state/consumer.log"
    echo "NATIVE_CONSUMER_COMPLETE=$LITTLE_CLIP_DRIVE_TEST_FILESYSTEM:$mode:$consumer"
    rm -rf "$source" "$state"
done
done
