//! Internal workers enabled by the workbench studios.
pub fn run() -> bool {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--internal-network-probe")
    {
        crate::tools::run_network_probe();
        return true;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--internal-countdown")
    {
        crate::tools::run_countdown_worker();
        return true;
    }
    clip_studios::worker_cli::run()
}
