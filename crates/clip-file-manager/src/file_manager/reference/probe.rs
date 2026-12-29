//! Positive identification on the preview worker only. Never change the file offset.
use std::{
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(in crate::file_manager) fn candidate(path: &Path) -> bool {
    little_clip_core::file_format::artwork_probe_extension(path).is_some()
        || matches!(
            little_clip_core::file_format::lowercase_extension(path).as_deref(),
            Some("xml" | "json" | "mat" | "nc" | "pfm" | "fnt")
        )
}

pub(in crate::file_manager) fn recognize(
    file: &File,
    path: &Path,
    token: &AtomicBool,
) -> Option<&'static str> {
    if token.load(Ordering::Relaxed) || !candidate(path) {
        return None;
    }
    use little_clip_core::file_format::{artwork_probe_extension, lowercase_extension};
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let ext = artwork_probe_extension(path)
        .map(std::borrow::Cow::Borrowed)
        .or_else(|| lowercase_extension(path))?;
    let count = match ext.as_ref() {
        "json" | "xml" if len > 8 << 20 => return None,
        "json" | "xml" => len,
        "mat" | "nc" => len.min(128),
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

fn identify(ext: &str, bytes: &[u8]) -> Option<&'static str> {
    match ext {
        "pfm" | "fnt" => windows_font(ext, bytes),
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
        "json" if clip_file_formats::inspection::blocks::detect_json(bytes) => Some("blocks"),
        "xml" if clip_file_formats::inspection::blocks::detect_xml(bytes) => Some("blocks"),
        _ => little_clip_core::file_format::artwork_signature(ext, bytes),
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
