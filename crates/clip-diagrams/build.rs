#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "The build script runs the pinned toolchains before core is available"
)]
//! Build pinned local engines and publish immutable companion artifacts.
#[path = "build/label_metrics.rs"]
mod label_metrics;

use std::{
    collections::hash_map::DefaultHasher,
    env, fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

fn main() -> ExitCode {
    match build() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Diagram companion build failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn build() -> Result<(), String> {
    let root = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").ok_or("Cargo did not set CARGO_MANIFEST_DIR")?,
    )
    .join("../..");
    for path in [
        "scripts/goat-renderer",
        "vendor/goat",
        "vendor/tdewolff-parse",
        "vendor/ditaa",
        "vendor/umlet",
        "crates/little-clip-render/assets/fonts/graphviz/Cousine-Bold.ttf",
        "crates/little-clip-render/assets/fonts/graphviz/Cousine-Regular.ttf",
        "crates/little-clip-render/assets/fonts/graphviz/Tinos-Regular.ttf",
        "crates/little-clip-render/assets/fonts/graphviz/Arimo[wght].ttf",
        "crates/little-clip-render/assets/fonts/graphviz/OFL-Cousine.txt",
        "crates/little-clip-render/assets/fonts/graphviz/OFL-Tinos.txt",
        "crates/little-clip-render/assets/fonts/graphviz/OFL-Arimo.txt",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }
    println!("cargo:rerun-if-env-changed=LITTLE_CLIP_GO");
    println!("cargo:rerun-if-env-changed=LITTLE_CLIP_JAVAC");
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("Cargo did not set OUT_DIR")?);
    label_metrics::generate(&root, &out).map_err(|e| format!("Arimo preview metrics: {e}"))?;
    compile_engines(&root, &out)?;
    build_goat(&root, &out)?;
    for (family, directory) in [("DITAA", "ditaa"), ("UMLET", "umlet")] {
        let companion = out.join(format!("clip-{directory}.jar"));
        let mut python = Command::new("python3");
        python
            .arg(root.join(format!("vendor/{directory}/build.py")))
            .arg(&companion);
        run(
            &mut python,
            &format!(
                "{family} (requires Python 3 and JDK 11+, configurable with LITTLE_CLIP_JAVAC)"
            ),
        )?;
        publish(&companion, &out, &format!("clip-{directory}"), family)?;
    }
    Ok(())
}

fn build_goat(root: &Path, out: &Path) -> Result<(), String> {
    let target_os =
        env::var("CARGO_CFG_TARGET_OS").map_err(|error| format!("Cargo target OS: {error}"))?;
    let go_os = match target_os.as_str() {
        "macos" => "darwin",
        "linux" | "windows" | "freebsd" | "openbsd" | "netbsd" => &target_os,
        other => return Err(format!("Bundled GoAT does not support the {other} target")),
    };
    let arch = env::var("CARGO_CFG_TARGET_ARCH")
        .map_err(|error| format!("Cargo target architecture: {error}"))?;
    let go_arch = match arch.as_str() {
        "x86_64" => "amd64",
        "x86" => "386",
        "aarch64" => "arm64",
        "arm" | "riscv64" => &arch,
        other => {
            return Err(format!(
                "Bundled GoAT does not support the {other} architecture"
            ));
        }
    };
    let suffix = if target_os == "windows" { ".exe" } else { "" };
    let binary = out.join(format!("clip-goat{suffix}"));
    let mut go = Command::new(env::var_os("LITTLE_CLIP_GO").unwrap_or_else(|| "go".into()));
    go.current_dir(root.join("scripts/goat-renderer"))
        .args([
            "build",
            "-mod=readonly",
            "-trimpath",
            "-buildvcs=false",
            "-p",
            "1",
            "-ldflags=-s -w",
            "-o",
        ])
        .arg(&binary)
        .arg(".")
        .env("GOOS", go_os)
        .env("GOARCH", go_arch)
        .env("CGO_ENABLED", "0")
        .env("GOPROXY", "off")
        .env("GOSUMDB", "off")
        .env("GOTOOLCHAIN", "local")
        .env("GOMAXPROCS", "2");
    run(
        &mut go,
        "GoAT (requires Go 1.25+, configurable with LITTLE_CLIP_GO)",
    )?;
    publish(&binary, out, "clip-goat", "GOAT")
}

// Compile the pinned UMD libraries once. No document or path selected at
// runtime can enter this bytecode. Build and target use the same QuickJS.
fn compile_engines(root: &Path, out: &Path) -> Result<(), String> {
    let endian = env::var("CARGO_CFG_TARGET_ENDIAN").map_err(|e| e.to_string())?;
    let runtime = rquickjs::Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_max_stack_size(4 * 1024 * 1024);
    let engines: &[(&str, &[&str])] = &[
        ("vega", &["vega-js/build/vega.js"]),
        ("vega-lite", &["vega-lite-js/build/vega-lite.min.js"]),
        ("bytefield", &["bytefield-svg/lib.js"]),
        (
            "nomnoml",
            &["graphre/dist/graphre.js", "nomnoml/dist/nomnoml.js"],
        ),
        (
            "wavedrom",
            &[
                "wavedrom/wavedrom.unpkg.js",
                "wavedrom/skins/narrow.js",
                "wavedrom/skins/dark.js",
                "wavedrom/skins/lowkey.js",
                "wavedrom/skins/narrower.js",
                "wavedrom/skins/narrowerer.js",
            ],
        ),
    ];
    for &(name, files) in engines {
        // A UMD script expects the global object as its top-level `this`.
        let mut source = String::from("(function() {\n");
        for file in files {
            let path = root.join("vendor").join(file);
            println!("cargo:rerun-if-changed={}", path.display());
            source.push_str(&fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?);
            source.push_str("\n;\n");
        }
        if name == "wavedrom" {
            source.push_str("globalThis.WaveSkin = WaveSkin;\n");
        }
        source.push_str("}).call(globalThis);\n");
        let context = rquickjs::Context::full(&runtime).map_err(|e| e.to_string())?;
        let bytes = context.with(|ctx| {
            use rquickjs::{CatchResultExt, Module, WriteOptions, WriteOptionsEndianness};
            let options = WriteOptions {
                endianness: if endian == "little" {
                    WriteOptionsEndianness::Little
                } else {
                    WriteOptionsEndianness::Big
                },
                strip_source: true,
                strip_debug: true,
                ..Default::default()
            };
            Module::declare(ctx.clone(), name, source)
                .and_then(|module| module.write(options))
                .catch(&ctx)
                .map_err(|e| format!("Could not compile {name}: {e}"))
        })?;
        fs::write(out.join(format!("{name}.qjs")), bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn run(command: &mut Command, label: &str) -> Result<(), String> {
    let output = command.output().map_err(|error| {
        format!(
            "{label}: could not run {:?}: {error}",
            command.get_program()
        )
    })?;
    if !output.status.success() {
        return Err(format!(
            "{label}: exited with {}\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        ));
    }
    Ok(())
}

fn publish(artifact: &Path, out: &Path, stem: &str, family: &str) -> Result<(), String> {
    // Versioned sidecars avoid replacing an artifact in use and let older
    // running applications keep their exact helper during a rebuild. Cargo's
    // retained build directory is also a development/test fallback.
    let bytes = fs::read(artifact)
        .map_err(|error| format!("Read {family} artifact {}: {error}", artifact.display()))?;
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    let suffix = artifact
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let name = format!("{stem}-{:016x}{suffix}", hash.finish());
    let profile = out
        .ancestors()
        .nth(3)
        .ok_or("Cargo profile directory is unavailable")?;
    let bundled = profile.join(&name);
    if !bundled.exists() {
        let staging = profile.join(format!("{name}.tmp-{}", std::process::id()));
        let result = fs::copy(artifact, &staging).and_then(|_| fs::rename(&staging, &bundled));
        if let Err(error) = result {
            let _ = fs::remove_file(staging);
            return Err(format!(
                "Publish {family} companion {}: {error}",
                bundled.display()
            ));
        }
    }
    println!("cargo:rustc-env=LITTLE_CLIP_{family}_HELPER_NAME={name}");
    println!(
        "cargo:rustc-env=LITTLE_CLIP_{family}_HELPER_PATH={}",
        artifact.display()
    );
    Ok(())
}
