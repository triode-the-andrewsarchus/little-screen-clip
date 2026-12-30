//! Shared deployment, resource limits and diagnostics for local SVG companions.
use little_clip_core::{CommandError, CommandRequest};
use std::{path::PathBuf, time::Duration};

// Each adapter selects a fixed argument list. The submitted drawing is
// always stdin, never a command, path, JVM option or class name.
pub(super) enum Launcher {
    Native(&'static [&'static str]),
    Java,
}

impl Launcher {
    fn command(self, helper: PathBuf) -> CommandRequest {
        match self {
            Self::Native(args) => CommandRequest::new(helper).args(args),
            // These short-lived exports exit before higher JIT tiers can
            // recover their compilation cost. Keep class verification enabled.
            Self::Java => CommandRequest::new("java")
                .args([
                    "-XX:TieredStopAtLevel=1",
                    "-Xms16m",
                    "-Xmx128m",
                    "-Xss512k",
                    "-XX:+UseSerialGC",
                    "-XX:ReservedCodeCacheSize=32m",
                    "-XX:MaxMetaspaceSize=96m",
                    "-XX:CompressedClassSpaceSize=32m",
                    "-XX:ActiveProcessorCount=1",
                    "-XX:-UsePerfData",
                    "-Djava.awt.headless=true",
                    "-jar",
                ])
                .arg(helper),
        }
    }
}

pub(super) fn svg(
    name: &str,
    source: &str,
    helper_name: &str,
    helper_path: &str,
    launcher: Launcher,
) -> Result<String, String> {
    if source.len() > super::MAX_SOURCE {
        return Err(format!("{name} source exceeds the 256 KiB preview budget"));
    }
    let helper = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(helper_name)))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(helper_path));
    if !helper.is_file() {
        return Err(format!(
            "The {name} companion is missing. Install {helper_name} beside the application."
        ));
    }
    let output = launcher
        .command(helper)
        .stdin_bytes(source.as_bytes().to_vec())
        .resource_limit(rustix::process::Resource::As, super::MEMORY_LIMIT)
        .resource_limit(rustix::process::Resource::Cpu, 4)
        .timeout(Duration::from_secs(5))
        .max_output_bytes(super::MAX_SVG)
        .own_process_group()
        .die_with_parent()
        .run()
        .map_err(|error| match error {
            CommandError::TimedOut { timeout, .. } => format!(
                "The {name} preview took longer than {} seconds. Try a smaller diagram.",
                timeout.as_secs()
            ),
            CommandError::Spawn { ref program, .. } if program == "java" => format!(
                "{name} requires a local Java 11+ runtime. Could not launch Java ({error})."
            ),
            _ => format!("{name} companion could not run ({error})."),
        })?;
    if output.stdout_truncated {
        return Err(format!("{name} generated SVG exceeds the preview budget"));
    }
    if output.status.code().is_none() {
        // When the CPU limit or another signal terminates a helper, stderr
        // may contain only unrelated startup notices from the class loader.
        return Err(format!(
            "The {name} preview stopped ({}). Try a smaller diagram.",
            output.status
        ));
    }
    if !output.status.success() {
        let stderr = output.stderr_lossy();
        let diagnostic: String = stderr
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
            .unwrap_or(&stderr)
            .chars()
            .take(2048)
            .collect();
        if diagnostic.trim().is_empty() {
            return Err(format!("{name} companion failed: {}", output.status));
        }
        return Err(format!("{name}: {diagnostic}"));
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}

/// The small companion fixtures should stay as inert, outlined artwork.
#[cfg(test)]
#[track_caller]
pub(super) fn assert_outlined(svg: &str, warnings: &[String]) {
    assert!(warnings.is_empty(), "{warnings:?}");
    let doc = super::svg_document(svg).unwrap();
    assert!(doc.descendants().any(|node| {
        node.has_tag_name("path") && node.attribute("d").is_some_and(|d| !d.trim().is_empty())
    }));
    for tag in ["text", "script"] {
        assert!(
            !doc.descendants().any(|node| node.has_tag_name(tag)),
            "unexpected <{tag}>"
        );
    }
}
