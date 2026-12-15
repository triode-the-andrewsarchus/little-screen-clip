//! Exercise the companion shipped beside the daemon, including its toolchain assets.
#[test]
fn standalone_worker_uses_the_host_protocol() {
    clip_diagram_protocol::test_support::assert_worker(env!("CARGO_BIN_EXE_clip-diagram-worker"));
}
