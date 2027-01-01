//! Positive identification on the preview worker only. Never change the file offset.
use std::{
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Text formats that keep their source editor alongside a decoded view.
pub fn source_ext(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?;
    super::linux_config::EXTENSIONS
        .iter()
        .copied()
        .chain(["scala", "scl"])
        .find(|candidate| ext.eq_ignore_ascii_case(candidate))
}

/// Whether detection needs the filename as well as a suffix decision.
pub fn specialized(path: &Path) -> bool {
    super::boot::candidate(path).is_some()
        || super::profile::candidate(path)
        || path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("pgm"))
        || source_ext(path).is_some()
}

/// Tests a filename without opening it. The worker checks the actual bytes.
pub fn candidate(path: &Path) -> bool {
    specialized(path)
        || little_clip_core::file_format::artwork_probe_extension(path).is_some()
        || matches!(
            little_clip_core::file_format::lowercase_extension(path).as_deref(),
            Some(
                "tif"
                    | "tiff"
                    | "geotiff"
                    | "geotif"
                    | "cog"
                    | "hgt"
                    | "grd"
                    | "asc"
                    | "bt"
                    | "dts"
                    | "map"
                    | "bit"
                    | "sof"
                    | "svf"
                    | "hex"
                    | "xml"
                    | "json"
                    | "mat"
                    | "nc"
                    | "pfm"
                    | "fnt"
                    | "mpd"
                    | "img"
                    | "key"
            )
        )
}

fn special_format(file: &File, path: &Path, len: usize) -> Option<&'static str> {
    use super::{linux_config, profile, visual};
    if let Some(ext) = source_ext(path) {
        let mut head = vec![0; len.min(65536)];
        file.read_exact_at(&mut head, 0).ok()?;
        return match ext {
            "scala" | "scl" => visual::recognizes_scale(&head),
            _ => linux_config::recognizes(ext, &head),
        }
        .then_some(ext);
    }
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pgm"))
    {
        let mut head = [0; 20];
        let prefix = &mut head[..len.min(20)];
        file.read_exact_at(prefix, 0).ok()?;
        return little_clip_core::file_format::program_header(prefix).then_some("pgm");
    }
    if profile::candidate(path) {
        let limit = match little_clip_core::file_format::lowercase_extension(path).as_deref() {
            Some("json" | "trace") => 65536,
            Some("etl") => 104,
            _ => 32,
        };
        let mut bytes = vec![0; len.min(limit)];
        file.read_exact_at(&mut bytes, 0).ok()?;
        if let Some(tag) = profile::identify(path, &bytes) {
            return Some(tag);
        }
    }
    let hint = super::boot::candidate(path)?;
    let mut bytes = vec![0; len.min(if hint == "boot-loader" { 1 << 20 } else { 8192 })];
    file.read_exact_at(&mut bytes, 0).ok()?;
    super::boot::recognize(hint, &bytes)
}

/// Identifies a specialized reader from bounded, position-independent reads.
/// Returns no reader on mismatch or cancellation.
pub fn recognize(file: &File, path: &Path, token: &AtomicBool) -> Option<&'static str> {
    if token.load(Ordering::Relaxed) || !candidate(path) {
        return None;
    }
    use little_clip_core::file_format::{artwork_probe_extension, lowercase_extension};
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if let Some(tag) = super::raster_gis::identify(file, path, len) {
        return Some(tag);
    }
    if let Some(tag) = special_format(file, path, len) {
        return Some(tag);
    }
    let ext = artwork_probe_extension(path)
        .map(std::borrow::Cow::Borrowed)
        .or_else(|| lowercase_extension(path))?;
    let count = match ext.as_ref() {
        "json" | "xml" if len > 8 << 20 => return None,
        "json" | "xml" => len,
        "mat" | "nc" => len.min(128),
        "img" => len.min(32774),
        "key" => len.min(4),
        _ => len.min(8192),
    };
    let mut bytes = vec![0; count];
    file.read_exact_at(&mut bytes, 0).ok()?;
    identify(ext.as_ref(), &bytes)
}

// PFM is also a float image and FNT can be a text BMFont descriptor.
// Both Windows formats have the same initial device font header.
fn windows_font(ext: &str, bytes: &[u8]) -> Option<&'static str> {
    let header = bytes.first_chunk::<118>()?;
    if header[0] != 0 || header[95] > header[96] {
        return None;
    }
    match (ext, header[1]) {
        ("pfm", 1) if bytes.len() >= 147 && bytes[117..119] == [30, 0] => Some("pfm"),
        ("fnt", 2 | 3) if header[88..90] != [0, 0] => Some("fnt"),
        _ => None,
    }
}

// GEM bitmaps and arbitrary firmware also use .img. Require an on-disk
// signature before queuing the filesystem reader.
fn disk_image(b: &[u8]) -> bool {
    b.get(510..512) == Some(b"\x55\xaa")
        || b.get(512..520) == Some(b"EFI PART")
        || b.get(4096..4104) == Some(b"EFI PART")
        || b.get(1080..1082) == Some(b"\x53\xef")
        || matches!(b.get(1024..1026), Some(b"H+" | b"HX" | b"BD"))
        || b.get(32769..32774) == Some(b"CD001")
        || b.get(32..36) == Some(b"NXSB")
        || matches!(b.get(..4), Some(b"hsqs" | b"XFSB"))
}

fn dash(bytes: &[u8]) -> bool {
    // Check the first element, tolerating a BOM, XML prolog, comments and namespace prefix.
    bytes
        .split(|b| *b == b'<')
        .skip(1)
        .find(|tag| !matches!(tag.first(), Some(b'?' | b'!')))
        .is_some_and(|tag| {
            let name = tag
                .split(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
                .next()
                .unwrap_or_default();
            name == b"MPD" || name.ends_with(b":MPD")
        })
}

fn embedded(ext: &str, bytes: &[u8]) -> Option<&'static str> {
    use super::{engineering, hardware};
    match ext {
        "hex" => {
            let bytes = bytes
                .strip_prefix(b"\xef\xbb\xbf")
                .unwrap_or(bytes)
                .trim_ascii_start();
            bytes
                .strip_prefix(b":")?
                .get(..10)?
                .iter()
                .all(u8::is_ascii_hexdigit)
                .then_some("hex")
        }
        "dts" => hardware::recognizes(ext, bytes).then_some("dts"),
        _ => ["map", "bit", "sof", "svf"]
            .into_iter()
            .find(|s| *s == ext && engineering::recognizes(ext, bytes)),
    }
}

fn identify(ext: &str, bytes: &[u8]) -> Option<&'static str> {
    match ext {
        "pfm" | "fnt" => windows_font(ext, bytes),
        "key" if bytes.starts_with(b"PK\x03\x04") => Some("key"),
        "mpd" if dash(bytes) => Some("mpd"),
        "img" if disk_image(bytes) => Some("img"),
        "nc" if bytes.starts_with(b"\x89HDF\r\n\x1a\n")
            || matches!(bytes.get(..4), Some(b"CDF\x01" | b"CDF\x02" | b"CDF\x05")) =>
        {
            Some("nc")
        }
        "mat"
            if bytes.starts_with(b"MATLAB ")
                || matches!(bytes.get(126..128), Some(b"IM" | b"MI"))
                    && bytes
                        .get(124..126)
                        .is_some_and(|v| matches!(v, [0, 1] | [1, 0] | [0, 2] | [2, 0])) =>
        {
            Some("mat")
        }
        "json" if super::blocks::detect_json(bytes) => Some("blocks"),
        "xml" if super::blocks::detect_xml(bytes) => Some("blocks"),
        _ => embedded(ext, bytes)
            .or_else(|| little_clip_core::file_format::artwork_signature(ext, bytes)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};
    #[test]
    fn ambiguous_extensions_need_structural_evidence_and_preserve_offset() {
        assert_eq!(identify("pfm", b"PF\n320 240\n-1.0\n"), None);
        assert_eq!(identify("fnt", b"info face=Pier size=14"), None);
        assert_eq!(
            identify("xml", br#"<xml><block id="a" type="text_print"/></xml>"#),
            Some("blocks")
        );
        assert_eq!(
            identify("json", br#"{"blocks":[{"type":"text_print"}]}"#),
            Some("blocks")
        );
        assert_eq!(
            identify("xml", br#"<xml><!-- <block type="x"/> --></xml>"#),
            None
        );
        for (name, data, expected) in [
            (
                "plain.json",
                br#"{"nodes":[],"title":"notes"}"#.as_slice(),
                None,
            ),
            ("private.key", b"-----BEGIN PRIVATE KEY-----", None),
            ("model.mpd", b"0 FILE figure.ldr", None),
            (
                "stream.MPD",
                br#"<?xml version="1.0"?><dash:MPD />"#,
                Some("mpd"),
            ),
            ("audio.dts", b"\x7f\xfe\x80\x01", None),
            ("board.dts", b"/dts-v1/;\n/ {};", Some("dts")),
            ("source.map", br#"{"version":3,"mappings":"AAAA"}"#, None),
            ("tag.hex", b"00112233445566778899AABBCCDDEEFF", None),
            (
                "flash.hex",
                b":04200000FF010002DA\n:00000001FF\n",
                Some("hex"),
            ),
            ("unknown.bit", b"unrelated bit array", None),
            ("bitmap.img", b"\x00\x01\x00\x08", None),
            ("record.xml", b"<xml><note>block</note></xml>", None),
            (
                "part.prt.17",
                b"#UGC:2 PART 9\n#-END_OF_UGC_HEADER\n",
                Some("prt"),
            ),
            (
                "drawing.drw.10",
                b"#UGC:2 PART 9\n#-END_OF_UGC_HEADER\n",
                None,
            ),
            ("assembly.ASM", b".section .text\nmov rax, 1", None),
            ("part.prt", b"SPLMSSTR", None),
            ("part.nc", b"G01 X100", None),
            ("shader.mat", b"%YAML 1.1", None),
            ("weather.NC", b"CDF\x02", Some("nc")),
            ("array.MAT", b"MATLAB 5.0 MAT-file", Some("mat")),
            (
                "code.xml",
                br#"<xml><block type="controls_if"/></xml>"#,
                Some("blocks"),
            ),
        ] {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(data).unwrap();
            assert_eq!(
                recognize(&file, Path::new(name), &AtomicBool::new(false)),
                expected
            );
            assert_eq!(file.stream_position().unwrap(), data.len() as u64);
        }
    }
}
