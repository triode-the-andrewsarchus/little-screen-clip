use super::*;
use std::fs;

fn preview(name: &str, bytes: &[u8]) -> Option<Preview> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    assert!(candidate(&path), "{name}");
    load(&path, &AtomicBool::new(false))
}

fn summary(name: &str, bytes: &[u8]) -> Summary {
    let Some(Preview::Summary(summary)) = preview(name, bytes) else {
        panic!("expected a summary for {name}");
    };
    summary
}

fn thumbnail(name: &str, bytes: &[u8]) -> little_clip_core::ImageThumbnail {
    let Some(Preview::Page(page)) = preview(name, bytes) else {
        panic!("expected a thumbnail for {name}");
    };
    page.thumbnail
}

#[test]
fn distinguishes_contacts_from_variant_call_files() {
    let bytes = b"BEGIN:VCARD\nFN:Casey Example\nORG:Harbor Office\nTEL:+1-555-0100\nEND:VCARD\n";
    for name in ["contact.vcf", "contact.vcard"] {
        let card = summary(name, bytes);
        assert_eq!(card.title, "Casey Example");
        assert!(card.rows.iter().any(|(_, value)| value == "Harbor Office"));
    }
    assert!(preview("genome.vcf", b"##fileformat=VCFv4.3\n#CHROM\tPOS\tID\n").is_none());
}

#[test]
fn displays_palette_colors_and_the_graded_lut_chart() {
    let mut act = vec![0; 772];
    act[..6].copy_from_slice(&[255, 0, 0, 0, 0, 255]);
    act[769] = 2;
    let mut ase = b"ASEF\0\x01\0\0\0\0\0\x01\0\x01\0\0\0\x16\0\x02\0R\0\0RGB ".to_vec();
    ase.extend([1.0_f32, 0., 0.].into_iter().flat_map(f32::to_be_bytes));
    for (name, bytes) in [
        ("palette.act", act.as_slice()),
        ("palette.ASE", ase.as_slice()),
        ("palette.gpl", b"GIMP Palette\n255 0 0 Red\n0 0 255 Blue\n"),
        ("palette.pal", b"JASC-PAL\n0100\n2\n255 0 0\n0 0 255\n"),
    ] {
        let image = thumbnail(name, bytes);
        assert!(
            image
                .premultiplied_rgba
                .as_chunks::<4>()
                .0
                .contains(&[255, 0, 0, 255]),
            "{name}"
        );
    }
    let lut = b"LUT_3D_SIZE 2\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n0 0 0\n";
    let chart = thumbnail("black.cube", lut);
    assert!(chart.width <= 320 && chart.height <= 192);
    let width = chart.width as usize;
    let row = &chart.premultiplied_rgba.as_chunks::<4>().0[width * 5..width * 6];
    assert!(row[..width / 3].iter().any(|px| px != &[0, 0, 0, 255]));
    assert!(row[width * 2 / 3..].iter().all(|px| px == &[0, 0, 0, 255]));
    assert!(preview("not-a-palette.ase", b"Unrelated data").is_none());
}

#[test]
fn lists_playlist_entries_without_loading_media_and_distinguishes_hls() {
    for (name, bytes, expected) in [
        ("station.m3u", b"#EXTM3U\n#EXTINF:2,Intro\nhttps://example.invalid/audio.mp3".as_slice(), "Intro"),
        ("station.m3u8", b"#EXTM3U\n#EXTINF:2,Intro\nmissing.mp3", "Intro"),
        ("station.pls", b"[playlist]\nFile1=missing.mp3\nTitle1=Intro\n", "Intro"),
        ("station.asx", b"<asx><entry><title>Intro</title><ref href=\"missing.mp3\"/></entry></asx>", "Intro"),
        ("station.xspf", b"<playlist><trackList><track><title>Intro</title><location>missing.mp3</location></track></trackList></playlist>", "Intro"),
        ("album.cue", b"TITLE \"Program\"\nFILE \"missing.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"Intro\"\nINDEX 01 00:07:00\n", "00:07:00  Intro"),
    ] {
        let card = summary(name, bytes);
        assert_eq!(card.rows[0].1, expected, "{name}");
        assert_eq!(card.rows[0].0, "Track 1", "{name}");
    }

    let hls = b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2600000,RESOLUTION=1280x720\nhttps://example.invalid/stream.m3u8\n";
    for name in ["stream.m3u", "stream.m3u8"] {
        let card = summary(name, hls);
        assert_eq!(card.title, "HLS · 1 variant");
        assert_eq!(card.rows[0].0, "Variant 1 · 1280x720");
    }
    let card = summary(
        "media.m3u8",
        b"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:4\n#EXTINF:5,\nsegment.m4s\n#EXT-X-ENDLIST\n",
    );
    assert_eq!(card.rows[0].0, "Segment 4");
    assert!(
        preview(
            "broken.m3u8",
            b"#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:NaN,\nsegment.m4s"
        )
        .is_none()
    );
}

#[test]
fn displays_only_explicit_web_shortcut_addresses() {
    for name in [
        "doc.gdoc",
        "draw.gdraw",
        "form.gform",
        "sheet.gsheet",
        "slides.gslides",
    ] {
        let card = summary(
            name,
            br#"{"url":"https://docs.example.invalid/a","owner":"ignored"}"#,
        );
        assert_eq!(card.title, "docs.example.invalid");
        assert_eq!(card.rows[0].1, "https://docs.example.invalid/a");
    }
    let card = summary(
        "site.url",
        b"[InternetShortcut]\nURL=https://example.invalid/\n",
    );
    assert_eq!(card.rows[0].1, "https://example.invalid/");
    let card = summary("site.webloc", b"<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>URL</key><string>https://example.invalid/</string></dict></plist>");
    assert_eq!(card.rows[0].1, "https://example.invalid/");
    assert!(preview("id.gdoc", br#"{"doc_id":"unresolved"}"#).is_none());
    assert!(preview("local.url", b"URL=file:///home/abc").is_none());
}

#[test]
fn summarizes_passively_parsed_notation() {
    const XML: &[u8] = b"<score-partwise><part><measure><note><pitch><step>D</step><octave>4</octave></pitch><type>quarter</type></note></measure></part></score-partwise>";
    for (name, bytes) in [
        ("tune.abc", b"X:1\nL:1/4\nK:C\nD |\n".as_slice()),
        ("fragment.ly", b"{ d'4 | }"),
        ("fragment.ily", b"{ d'4 | }"),
        ("score.musicxml", XML),
        ("score.mxl", include_bytes!("fixtures/sample.mxl")),
    ] {
        let card = summary(name, bytes);
        assert_eq!(card.rows[0].1, "1", "{name}");
        assert_eq!(card.rows[3].1, "D4 – D4", "{name}");
    }
}

fn sprite_fixture() -> Vec<u8> {
    let layer = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 1, 0, b'A'];
    let cel = [
        0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 90, 180, 0, 255, 0, 0, 250,
        255,
    ];
    let mut sprite = vec![0; 128 + 16];
    sprite[4..16].copy_from_slice(&[0xe0, 0xa5, 1, 0, 2, 0, 1, 0, 32, 0, 1, 0]);
    sprite[132..138].copy_from_slice(&[0xfa, 0xf1, 2, 0, 100, 0]);
    for (kind, chunk) in [(0x2004u16, layer.as_slice()), (0x2005, cel.as_slice())] {
        sprite.extend(((chunk.len() + 6) as u32).to_le_bytes());
        sprite.extend(kind.to_le_bytes());
        sprite.extend(chunk);
    }
    let size = sprite.len() as u32;
    sprite[..4].copy_from_slice(&size.to_le_bytes());
    sprite[128..132].copy_from_slice(&(size - 128).to_le_bytes());
    sprite
}

#[test]
#[ignore = "requires the clip-sprite-worker executable beside the test binary"]
fn renders_the_saved_sprite_frame_with_the_packaged_helper() {
    for name in ["animation.ase", "animation.aseprite"] {
        let image = thumbnail(name, &sprite_fixture());
        assert_eq!(image.width, 2 * image.height);
        assert!(image.width > 2);
        let pixels = image.premultiplied_rgba.as_chunks::<4>().0;
        assert_eq!(pixels[0], [90, 180, 0, 255]);
        assert_eq!(pixels[image.width as usize / 2], [0, 0, 250, 255]);
    }
}
