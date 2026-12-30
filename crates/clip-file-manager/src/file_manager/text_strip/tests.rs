use super::*;
use std::{
    io::{Cursor, Write},
    sync::atomic::AtomicBool,
};

fn expanded(bin: &Bin) -> [[u64; COLORS.len()]; COLUMNS] {
    std::array::from_fn(|i| {
        let mut counts = [0; COLORS.len()];
        bin.cells.accumulate(i..i + 1, &mut counts);
        counts
    })
}

fn document(name: &str, bytes: &[u8]) -> std::sync::Arc<Document> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    load(&path, &AtomicBool::new(false)).unwrap()
}

#[test]
fn page_metadata_summaries_prioritize_hugo_fields_across_all_front_matter_formats() {
    for source in [
        "---\ntitle: Notes\ndate: '2026-11-12'\ndraft: false\ntags: [rust, diagrams]\n---\n# Body\n",
        "+++\ntitle = 'Notes'\ndate = 2026-11-12\ndraft = false\ntags = ['rust', 'diagrams']\n+++\n# Body\n",
        ";;;\n{\"title\":\"Notes\",\"date\":\"2026-11-12\",\"draft\":false,\"tags\":[\"rust\",\"diagrams\"]}\n;;;\n# Body\n",
        "{\"title\":\"Notes\",\"date\":\"2026-11-12\",\"draft\":false,\"tags\":[\"rust\",\"diagrams\"]}\n# Body\n",
    ] {
        let doc = document("page.md", source.as_bytes());
        let metadata = doc.metadata.as_ref().unwrap();
        assert_eq!(metadata.fields[0], ("title".into(), "Notes".into()));
        assert_eq!(metadata.fields[1], ("date".into(), "2026-11-12".into()));
        assert_eq!(metadata.fields[2], ("draft".into(), "false".into()));
        assert!(metadata.fields[3].1.contains("diagrams"));
        assert_eq!(doc.lines, source.lines().count() as u64);
    }
    assert!(
        document("data.json", b"{\"title\":\"Notes\"}\n")
            .metadata
            .is_none()
    );
}

#[test]
fn page_metadata_survives_long_descriptions_and_does_not_grow_the_preview_row() {
    let source = format!(
        "---\ndescription: {}\ntitle: Long page\ndraft: true\n---\n# Body\n",
        "x".repeat(9000)
    );
    let doc = document("page.md", source.as_bytes());
    let metadata = doc.metadata.as_ref().unwrap();
    assert_eq!(metadata.fields[0].1, "Long page");
    let ctx = egui::Context::default();
    let _ = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
        ctx.root_ui(|ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                for width in [320.0, 800.0] {
                    let rect =
                        egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(width, 64.0));
                    let text = metadata.show(
                        ui,
                        rect,
                        egui::Id::unique(width.to_bits()),
                        &little_clip_core::palette::AppPalette::default(),
                    );
                    assert_eq!(text.top(), rect.top());
                    assert_eq!(text.bottom(), rect.bottom());
                    assert_eq!(text.right(), rect.right());
                    assert!(text.width() >= 160.0);
                    assert_eq!(text == rect, width < 360.0);
                }
            })
        });
    });
}

#[test]
fn shared_minimaps_keep_file_identity_and_syntax_separate() {
    let body = b"fn shared_minimap() { let number = 417; }\n";
    let left = document("one.rs", body);
    let right = document("two.rs", body);
    let plain = document("three.txt", body);
    assert!(std::sync::Arc::ptr_eq(&left.minimap, &right.minimap));
    assert_ne!(left.source.path(), right.source.path());
    assert!(!std::sync::Arc::ptr_eq(&left.minimap, &plain.minimap));
    assert_ne!(left.minimap.bins[0].cells, plain.minimap.bins[0].cells);
}

#[test]
fn progressive_map_keeps_line_ranges_and_reuses_finished_colors() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("outline.rs");
    let text = "// Progressive geometry\r\nfn map() {\n\tlet label = \"雪\";\r}\n";
    std::fs::write(&path, text).unwrap();
    let cancel = AtomicBool::new(false);
    let (outline, work) = read(&path, &cancel, true).unwrap();
    let finished = work.unwrap().finish(&cancel).unwrap();
    let geometry = |doc: &Document| {
        doc.minimap
            .bins
            .iter()
            .map(|bin| {
                (
                    bin.start,
                    bin.end,
                    bin.bytes.clone(),
                    bin.last_line.clone(),
                    expanded(bin)
                        .iter()
                        .map(|cell| cell.iter().sum::<u64>())
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(geometry(&outline), geometry(&finished));
    assert_eq!(outline.minimap.columns, finished.minimap.columns);
    let has_colors = |doc: &Document| {
        doc.minimap.bins.iter().any(|bin| {
            expanded(bin)
                .iter()
                .any(|cell| cell[1..].iter().any(|&count| count != 0))
        })
    };
    assert!(!has_colors(&outline));
    assert!(has_colors(&finished));
    let (again, deferred) = read(&path, &cancel, true).unwrap();
    assert!(deferred.is_none());
    assert!(std::sync::Arc::ptr_eq(&finished.minimap, &again.minimap));
}

#[test]
fn pending_colors_require_original_file_and_live_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pending.rs");
    std::fs::write(&path, "fn pending_color_255() {}\n").unwrap();
    let live = AtomicBool::new(false);
    let job = || read(&path, &live, true).unwrap().1.unwrap();
    assert!(job().finish(&AtomicBool::new(true)).is_err());
    let replaced = job();
    let replacement = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    std::fs::write(replacement.path(), "fn pending_color_256() {}\n").unwrap();
    replacement.persist(&path).unwrap();
    assert!(replaced.finish(&live).is_err());
    let (now, _) = read(&path, &live, true).unwrap();
    assert_eq!(now.minimap.bins[0].last_line, "fn pending_color_256() {}");
}

#[test]
fn progressive_reads_leave_plain_text_and_rendered_diagrams_single_pass() {
    let dir = tempfile::tempdir().unwrap();
    for (name, content) in [
        ("readme.txt", "a few words"),
        ("drawing.dot", "digraph { a -> b }"),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        let (doc, pending) = read(&path, &AtomicBool::new(false), true).unwrap();
        assert_eq!(doc.diagram.is_some(), name == "drawing.dot");
        assert!(pending.is_none());
    }
}

#[test]
fn same_length_edits_after_the_prefix_invalidate_streamed_minimaps() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("long.txt");
    let write = |tail: &str| {
        let text = format!("{}\n{tail}\n", "n".repeat((1 << 20) + 1));
        std::fs::write(&path, text).unwrap();
        load(&path, &AtomicBool::new(false)).unwrap()
    };
    let a = write("last");
    let b = load(&path, &AtomicBool::new(false)).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a.minimap, &b.minimap));
    let c = write("next");
    assert_eq!(a.minimap.bins.last().unwrap().last_line, "last");
    assert_eq!(c.minimap.bins.last().unwrap().last_line, "next");
}

#[test]
fn common_syntax_definitions_produce_colored_whole_file_summaries() {
    let examples = [
        ("rs", "// comment\nfn main() { let s = \"hello\"; }\n"),
        ("c", "/* comment */\nint main() { return 42; }\n"),
        (
            "cpp",
            "// comment\nclass Example { public: int value = 42; };\n",
        ),
        ("py", "# comment\ndef example():\n    return \"hello\"\n"),
        (
            "js",
            "// comment\nfunction example() { return \"hello\"; }\n",
        ),
        (
            "ts",
            "// comment\ninterface Example { value: string; }\nconst value = \"hello\";\n",
        ),
        ("sh", "#!/bin/sh\n# comment\necho \"hello\"\n"),
        ("md", "# Heading\n\n**Bold** and `code`\n"),
        ("json", "{\"name\": \"hello\", \"value\": 42}\n"),
        ("yaml", "# comment\nname: \"hello\"\nvalue: true\n"),
        (
            "toml",
            "# comment\n[section]\nname = \"hello\"\nvalue = true\n",
        ),
        ("xml", "<!-- comment -->\n<root name=\"hello\">42</root>\n"),
        ("html", "<!-- comment -->\n<p class=\"hello\">text</p>\n"),
        ("css", "/* comment */\np { color: #abcdef; }\n"),
        (
            "kdl",
            "// comment\nnode name=\"hello\" {\n    child #true\n}\n",
        ),
        ("conf", "# comment\n[section]\nname = \"hello\"\n"),
    ];
    for (extension, source) in examples {
        let doc = document(&format!("example.{extension}"), source.as_bytes());
        assert_eq!(doc.lines, source.lines().count() as u64, "{extension}");
        assert!(
            doc.minimap
                .bins
                .iter()
                .flat_map(expanded)
                .any(|cell| cell[2..].iter().any(|count| *count > 0)),
            "{extension}: no syntax colors"
        );
        assert_eq!(doc.minimap.bins.last().unwrap().end, doc.lines);
    }
}

#[test]
fn named_configuration_files_and_shebangs_select_syntax_without_extensions() {
    let examples = [
        (".env", "# Environment\nNAME=\"example\"\nENABLED=true\n"),
        (".editorconfig", "# Configuration\n[*.rs]\nindent_size=4\n"),
        (".gitconfig", "# Configuration\n[core]\neditor=\"vim\"\n"),
        ("Makefile", "# Make target\nall:\n\t@echo \"example\"\n"),
        (
            "script",
            "#!/usr/bin/env python3\n# Comment\ndef example():\n    return \"hello\"\n",
        ),
    ];
    for (name, source) in examples {
        let doc = document(name, source.as_bytes());
        assert_ne!(doc.language, "Text", "{name}: syntax was not detected");
        assert!(
            doc.minimap
                .bins
                .iter()
                .flat_map(expanded)
                .any(|cell| cell[1..].iter().any(|count| *count > 0)),
            "{name}: no highlighted syntax"
        );
    }
    let script = document("script", b"#!/usr/bin/env python3\nprint('example')\n");
    assert_eq!(script.badge, "PY");
    assert_eq!(document("notes.unknown", b"Plain notes.\n").badge, "TXT");
}

#[test]
fn typescript_extensions_are_disambiguated_from_transport_streams_off_thread() {
    let folder = tempfile::tempdir().unwrap();
    for extension in ["ts", "mts", "cts"] {
        let source = folder.path().join(format!("code.{extension}"));
        std::fs::write(&source, "interface Example { value: string; }\n").unwrap();
        let video = folder.path().join(format!("video.{extension}"));
        std::fs::write(&video, [0x47, 0x40, 0, 0x10, 0xff, 0xff]).unwrap();
        assert!(is_typescript_source(&source));
        assert!(!is_typescript_source(&video));
    }
    let entries = super::super::filesystem::read_directory(folder.path(), &AtomicBool::new(false))
        .unwrap()
        .entries;
    for entry in entries {
        if entry.name.starts_with("code.") {
            assert!(!entry.is_video());
            assert!(entry.typescript);
        }
        if entry.name == "video.ts" {
            assert!(entry.is_video());
        }
    }
}

#[test]
fn unicode_tabs_and_all_line_endings_have_matching_structure() {
    let sources = [
        "alpha\n\t界x\n\nend\n",
        "alpha\r\n\t界x\r\n\r\nend\r\n",
        "alpha\r\t界x\r\rend\r",
    ];
    let docs: Vec<_> = sources
        .iter()
        .map(|source| document("notes.txt", source.as_bytes()))
        .collect();
    for doc in &docs {
        assert_eq!(doc.lines, 4);
        assert!(
            expanded(&doc.minimap.bins[2])
                .iter()
                .all(|cell| cell.iter().all(|count| *count == 0))
        );
        let line = &doc.minimap.bins[1];
        assert!(
            expanded(line)[..4]
                .iter()
                .all(|cell| cell.iter().sum::<u64>() == 0)
        );
        assert!(
            expanded(line)[4..7]
                .iter()
                .all(|cell| cell.iter().sum::<u64>() == 1)
        );
        assert_eq!(
            line.excerpt[0]
                .spans()
                .map(|(text, _)| text)
                .collect::<String>(),
            "    界x"
        );
    }
    assert_eq!(docs[0].minimap.bins[1].cells, docs[1].minimap.bins[1].cells);
    assert_eq!(docs[0].minimap.bins[1].cells, docs[2].minimap.bins[1].cells);
}

#[test]
fn binary_unknown_and_lossy_known_sources_have_explicit_fallbacks() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("unknown.file");
    let cancelled = AtomicBool::new(false);
    std::fs::write(&path, b"binary\0payload").unwrap();
    assert!(load(&path, &cancelled).err().unwrap().contains("Binary"));
    std::fs::write(&path, b"invalid \xff data").unwrap();
    assert!(load(&path, &cancelled).err().unwrap().contains("non-UTF-8"));
    let lossy = document("notes.txt", b"invalid \xff data\n");
    assert!(lossy.note.contains("Lossy"));
    let oversized = folder.path().join("oversized.txt");
    std::fs::File::create(&oversized)
        .unwrap()
        .set_len(256 * 1024 * 1024 + 1)
        .unwrap();
    assert!(
        load(&oversized, &cancelled)
            .err()
            .unwrap()
            .contains("256 MiB")
    );
    let plain = document(
        "notes.unknown",
        b"A walk through the garden.\nAnother lovely day.\n",
    );
    assert_eq!(plain.language, "Text");
    assert!(
        plain
            .minimap
            .bins
            .iter()
            .flat_map(expanded)
            .all(|cell| cell[1..].iter().all(|count| *count == 0))
    );
}

#[test]
fn small_empty_files_long_lines_and_cancellation_are_bounded() {
    assert_eq!(document("empty.txt", b"").lines, 0);
    let long = format!("{}\nlast\n", "界\t".repeat(40_000));
    let doc = document("long.rs", long.as_bytes());
    assert_eq!(doc.lines, 2);
    assert!(doc.note.contains("Monochrome"));
    assert_eq!(doc.minimap.bins[1].excerpt[0].number, 2);
    assert!(
        doc.minimap.bins[0].excerpt[0]
            .spans()
            .map(|(text, _)| text.chars().count())
            .sum::<usize>()
            <= EXCERPT_COLUMNS + 1
    );
    assert!(stream::scan(&mut Cursor::new(b"hello"), &AtomicBool::new(true)).is_err());
    assert!(render(&doc, 500, 66, [[200; 3]; 9], &AtomicBool::new(true)).is_none());
    let combining = format!("a{}end\n", "\u{301}".repeat(10_000));
    let doc = document("combining.txt", combining.as_bytes());
    let excerpt: Vec<_> = doc.minimap.bins[0].excerpt[0].spans().collect();
    assert!(
        excerpt
            .iter()
            .map(|(text, _)| text.chars().count())
            .sum::<usize>()
            <= EXCERPT_COLUMNS + 1
    );
    assert!(excerpt.iter().map(|(text, _)| text.len()).sum::<usize>() <= EXCERPT_COLUMNS * 4 + 3);
}

#[test]
fn scans_check_controls_and_split_utf8_on_both_sides_of_chunk_boundaries() {
    let cancel = AtomicBool::new(false);
    for end in [15, 16, 17, 65_535, 65_536, 65_537] {
        let mut text = vec![b'x'; end - 1];
        text.extend_from_slice(b"\r\nab\r\nc");
        let shape = stream::scan(&mut text.as_slice(), &cancel).unwrap();
        assert_eq!(shape.lines, 3);
        assert_eq!(shape.longest, end - 1);
        text[end - 1] = 0x1b;
        assert!(stream::scan(&mut text.as_slice(), &cancel).is_err());
        text.truncate(end - 1);
        text.extend_from_slice("水\n".as_bytes());
        let shape = stream::scan(&mut text.as_slice(), &cancel).unwrap();
        assert!(!shape.lossy);
        assert_eq!(shape.longest, end + 2);
        text.truncate(end);
        text.extend_from_slice(b"not a continuation\n");
        assert!(stream::scan(&mut text.as_slice(), &cancel).unwrap().lossy);
    }
}

#[test]
fn borrowed_lines_retain_byte_offsets_across_buffer_boundaries() {
    let bytes = b"a\r\n\xc3\xa9\n\xff\rtail";
    let cancel = AtomicBool::new(false);
    for capacity in 1..=bytes.len() {
        let mut lines = stream::Lines::new(std::io::BufReader::with_capacity(capacity, &bytes[..]));
        for (expected, end) in [("a\n", 3), ("é\n", 6), ("�\n", 8), ("tail", 12)] {
            let (line, offset) = lines.next(&cancel).unwrap().unwrap();
            assert_eq!(line, expected);
            assert_eq!(offset, end);
        }
        assert!(lines.next(&cancel).unwrap().is_none());
    }
}

#[test]
fn raster_aggregates_empty_density_and_indentation_before_downsampling() {
    let wide = format!(" x\n\n   xxx{}x\n\n", " ".repeat(COLUMNS - 7));
    let doc = document("notes.txt", wide.as_bytes());
    assert_eq!(doc.minimap.columns, COLUMNS);
    let cancelled = AtomicBool::new(false);
    let image = render(&doc, 2, 96, [[200; 3]; 9], &cancelled).unwrap();
    let alpha = |x: usize, y: usize| image.premultiplied_rgba[(y * 2 + x) * 4 + 3];
    assert_eq!(alpha(0, 0), 0);
    assert_eq!(alpha(0, 1), 127);
    assert_eq!(alpha(0, 2), 0);
    assert_eq!(alpha(1, 2), 0);
    assert_eq!(alpha(1, 3), 127);
    assert_eq!(alpha(1, 5), 127);
    assert_eq!(alpha(1, COLUMNS - 1), 127);
    assert_eq!(doc.display_range(0.0, 2), 0..2);
    assert_eq!(doc.display_range(1.0, 2), 2..4);
    assert_eq!(
        image.premultiplied_rgba,
        render(&doc, 2, 96, [[200; 3]; 9], &cancelled)
            .unwrap()
            .premultiplied_rgba
    );
}

#[test]
fn sparse_documents_expand_strokes_with_two_pixel_gaps() {
    let doc = document("notes.txt", b"example\nexample\n");
    let image = render(&doc, 300, 64, [[200; 3]; 9], &AtomicBool::new(false)).unwrap();
    let occupied = image.premultiplied_rgba[..300 * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0)
        .count();
    assert_eq!(
        occupied, 296,
        "two source lines should each fill their slot except two gap pixels"
    );
}

#[test]
fn raster_uses_document_width_to_fit_strokes_to_available_height() {
    let doc = document("notes.txt", b"short\n              end\n");
    assert_eq!(doc.minimap.columns, 17);
    let image = render(&doc, 2, 68, [[200; 3]; 9], &AtomicBool::new(false)).unwrap();
    let alpha = |x: usize, y: usize| image.premultiplied_rgba[(y * 2 + x) * 4 + 3];
    assert_eq!(alpha(0, 0), 255);
    assert_eq!(alpha(0, 19), 255);
    assert_eq!(alpha(0, 20), 0);
    assert_eq!(alpha(1, 55), 0);
    assert_eq!(alpha(1, 56), 255);
    assert_eq!(alpha(1, 67), 255);
}

#[test]
fn million_line_file_keeps_whole_document_with_bounded_retained_data() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("million.txt");
    let mut writer = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    for _ in 0..1000 {
        writer.write_all("short\n".repeat(1000).as_bytes()).unwrap();
    }
    writer
        .write_all(b"                  DISTINCTIVE FINAL REGION\n")
        .unwrap();
    writer.flush().unwrap();
    let start = std::time::Instant::now();
    let doc = load(&path, &AtomicBool::new(false)).unwrap();
    assert_eq!(doc.lines, 1_000_001);
    assert_eq!(doc.minimap.bins.len(), BINS);
    assert_eq!(doc.minimap.bins.last().unwrap().end, doc.lines);
    assert!(
        expanded(doc.minimap.bins.last().unwrap())[25]
            .iter()
            .sum::<u64>()
            > 0
    );
    assert!(
        doc.minimap
            .bins
            .iter()
            .map(|bin| bin.excerpt.len())
            .sum::<usize>()
            <= BINS * EXCERPT_LINES
    );
    let raster_start = std::time::Instant::now();
    let image = render(&doc, 1000, 66, [[200; 3]; 9], &AtomicBool::new(false)).unwrap();
    eprintln!(
        "synthetic million-line preview: analysis={:?}, raster={:?}, retained_cells={} bytes, raster={} bytes",
        raster_start.duration_since(start),
        raster_start.elapsed(),
        doc.minimap
            .bins
            .iter()
            .map(|b| b.cells.heap_bytes())
            .sum::<usize>(),
        image.premultiplied_rgba.len()
    );
}

#[test]
fn shadowed_extensions_resolve_via_core_language_detection_and_highlight_c_block_comments() {
    let header = document(
        "header.h",
        b"/*\n * block comment\n */\nint declare_thing(int x);\n",
    );
    assert_eq!(header.language, "C");
    // All three lines of /* ... */ should share the comment color category, distinct from `int`.
    let opener_cat = header.minimap.bins[0].excerpt[0].runs[0].1;
    let middle_cat = header.minimap.bins[1].excerpt[0].runs[0].1;
    let closer_cat = header.minimap.bins[2].excerpt[0].runs[0].1;
    let keyword_cat = header.minimap.bins[3].excerpt[0].runs[0].1;
    assert_eq!(middle_cat, opener_cat);
    assert_eq!(closer_cat, opener_cat);
    assert_ne!(keyword_cat, opener_cat);

    let asm = document("boot.s", b".globl _start\n");
    assert_eq!(asm.language, "Assembly");

    let rescript = document("App.re", b"let make = () => 1;\n");
    assert_eq!(rescript.language, "ReScript");

    let sass = document("styles.sass", b"body { color: #123456; }\n");
    assert_eq!(sass.language, "CSS");

    let erd_xml = document("schema.erd", b"<diagram><node/></diagram>\n");
    assert_eq!(erd_xml.language, "XML");

    let multimarkdown = document("notes.mmd", b"# Notes\n\nPlain markdown paragraph.\n");
    assert_eq!(multimarkdown.language, "Markdown");
}

#[test]
fn detects_bom_and_line_endings_across_buffer_boundaries() {
    let bom_crlf = b"\xef\xbb\xbfhello\r\nworld\r\n";
    let doc = document("notes.txt", bom_crlf);
    assert!(doc.note.contains("UTF-8 BOM"), "note={}", doc.note);
    assert!(doc.note.contains("CRLF"), "note={}", doc.note);
    let metadata = doc.metadata.as_ref().unwrap();
    assert_eq!(metadata.fields[0], ("BOM".into(), "UTF-8 BOM".into()));
    assert_eq!(metadata.fields[1], ("line endings".into(), "CRLF".into()));

    let plain_lf = document("plain.txt", b"line one\nline two\n");
    assert!(plain_lf.metadata.is_none());
    assert!(plain_lf.note.is_empty());

    let mixed = document("mixed.txt", b"a\r\nb\nc\rd");
    assert!(mixed.note.contains("Mixed"), "note={}", mixed.note);

    let cr_only = document("old.txt", b"a\rb\rc");
    assert!(cr_only.note.contains("CR"), "note={}", cr_only.note);

    // Split a CRLF sequence across the 64 KiB read buffer boundary.
    let mut split = vec![b'x'; 64 * 1024 - 1];
    split.extend_from_slice(b"\r\ntail\r\n");
    let shape = stream::scan(&mut Cursor::new(split), &AtomicBool::new(false)).unwrap();
    assert_eq!(shape.line_endings, stream::LineEndings::Crlf);
    assert_eq!(shape.lines, 2);
}

#[test]
fn extracts_python_and_shell_header_metadata() {
    let py = b"#!/usr/bin/env python3\n# -*- coding: utf-8 -*-\n\"\"\"Summary line.\n\nDetails.\n\"\"\"\nx = 1\n";
    let py_doc = document("tool.py", py);
    let py_meta = py_doc.metadata.as_ref().unwrap();
    assert_eq!(
        py_meta.fields,
        vec![
            ("shebang".into(), "#!/usr/bin/env python3".into()),
            ("encoding".into(), "utf-8".into()),
            ("doc".into(), "Summary line.".into()),
        ]
    );

    let sh = b"#!/usr/bin/env -S bash -eu\necho ok\n";
    let sh_doc = document("run.sh", sh);
    let sh_meta = sh_doc.metadata.as_ref().unwrap();
    assert_eq!(
        sh_meta.fields,
        vec![
            ("shebang".into(), "#!/usr/bin/env -S bash -eu".into()),
            ("interpreter".into(), "bash".into()),
        ]
    );

    let direct_sh = document("script.sh", b"#!/bin/sh\necho ok\n");
    assert_eq!(
        direct_sh.metadata.as_ref().unwrap().fields[1],
        ("interpreter".into(), "sh".into())
    );
}
