//! Optional, explicit Windows imports. Never run yabridgectl, search for
//! prefixes, follow registration links or expose a host prefix. The system
//! adapter and one x86-64 PE module are mounted from sealed snapshots.
//! yabridge resolves the adjacent Windows file from its own Linux path.
use little_clip_core::{CommandRequest, kernel_interface};
use std::{
    fs::File,
    io::{Error, Result},
    os::unix::fs::FileExt,
    path::Path,
};

pub(super) struct Layout {
    pub format: &'static str,
    pub entry: &'static str,
    pub payload: &'static str,
    pub wrapper: &'static str,
    pub library: &'static str,
}

impl Layout {
    pub fn select(path: &Path) -> Result<Self> {
        let suffix = path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or_default();
        // Fixed guest paths also keep the original filename away from
        // Wine's script launchers. The name still contributes to identity.
        match suffix.to_ascii_lowercase().as_str() {
            "dll" => Ok(Self {
                format: "Win VST2",
                entry: "/plugin/effect.so",
                payload: "/plugin/effect.dll",
                wrapper: "/plugin/effect.so",
                library: "/usr/lib/libyabridge-vst2.so",
            }),
            "clap" | "clap-win" => Ok(Self {
                format: "Win CLAP",
                entry: "/plugin/effect.clap",
                payload: "/plugin/effect.clap-win",
                wrapper: "/plugin/effect.clap",
                library: "/usr/lib/libyabridge-clap.so",
            }),
            "vst3" => Ok(Self {
                format: "Win VST3",
                entry: "/plugin/effect.vst3",
                payload: "/plugin/effect.vst3/Contents/x86_64-win/effect.vst3",
                wrapper: "/plugin/effect.vst3/Contents/x86_64-linux/effect.so",
                library: "/usr/lib/libyabridge-vst3.so",
            }),
            _ => Err(Error::other(
                "Choose a 64-bit Windows .dll, .clap or .vst3 file",
            )),
        }
    }
}

/// Fast rejection of non-DLLs, native code and unsupported architectures.
/// Wine validates the full image inside the sandbox.
pub(super) fn validate(file: &File) -> Result<()> {
    let mut dos = [0; 64];
    let mut pe = [0; 26];
    let invalid = || Error::other("Expected a Windows x86-64 plug-in DLL (PE32+)");
    file.read_exact_at(&mut dos, 0).map_err(|_| invalid())?;
    let offset = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]);
    file.read_exact_at(&mut pe, offset.into())
        .map_err(|_| invalid())?;
    let machine = u16::from_le_bytes([pe[4], pe[5]]);
    let flags = u16::from_le_bytes([pe[22], pe[23]]);
    let magic = u16::from_le_bytes([pe[24], pe[25]]);
    if &dos[..2] != b"MZ"
        || &pe[..4] != b"PE\0\0"
        || machine != 0x8664
        || flags & 0x2000 == 0
        || magic != 0x20b
    {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn prepare(mut request: CommandRequest) -> Result<CommandRequest> {
    // Arch's packaged yabridge-host.exe launcher uses /bin/sh and dirname.
    // Do not inherit the host PATH or mount an entire executable directory.
    for tool in [
        "wine",
        "wineserver",
        "yabridge-host.exe",
        "yabridge-host.exe.so",
        "sh",
        "dirname",
    ] {
        let path = Path::new("/usr/bin").join(tool);
        let binary = kernel_interface::open_content(&path, true).map_err(|e| {
            Error::other(format!("Wine / yabridge requires {} ({e})", path.display()))
        })?;
        let (next, fd) = request.inherit_handle(&binary)?;
        request = next.arg("--ro-bind-fd").arg(fd.to_string()).arg(path);
    }
    // Separate, size-limited memory filesystem per invocation. The Wine
    // server and all prefix writes die with the worker's PID namespace.
    Ok(request
        .args([
            "--symlink",
            "usr/bin",
            "/bin",
            "--setenv",
            "PATH",
            "/usr/bin",
        ])
        .args(["--size", "536870912", "--tmpfs", "/prefix"])
        .args(["--setenv", "WINEPREFIX", "/prefix"])
        .args(["--setenv", "WINEDLLOVERRIDES", "mscoree,mshtml="])
        .args(["--setenv", "WINEDEBUG", "-all"])
        .args(["--setenv", "XDG_RUNTIME_DIR", "/tmp"])
        .args([
            "--setenv", "USER", "sandbox", "--setenv", "LOGNAME", "sandbox",
        ]))
}
