fn main() {
    println!("cargo::rustc-check-cfg=cfg(live_pipewire)");
    let source = "src/tools/live_audio/pipewire.c";
    println!("cargo::rerun-if-changed={source}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    match pkg_config::Config::new()
        .atleast_version("0.3.52")
        .probe("libpipewire-0.3")
    {
        Ok(lib) => {
            cc::Build::new()
                .file(source)
                .includes(lib.include_paths)
                .compile("clip_live");
            println!("cargo::rustc-cfg=live_pipewire");
        }
        Err(_) => println!(
            "cargo::warning=Live audio disabled. Install libpipewire-0.3-dev and rebuild to enable audio routing."
        ),
    }
}
