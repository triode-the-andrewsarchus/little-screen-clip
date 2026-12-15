fn main() {
    if !clip_diagrams::diagram::run_worker_cli() {
        eprintln!("Expected --internal-diagram-worker or --diagram-licenses");
        std::process::exit(2);
    }
}
