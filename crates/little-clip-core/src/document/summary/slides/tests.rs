use super::*;
use std::io::Write;
use zip::{ZipWriter, write::SimpleFileOptions};

const PAGE: &str = r#"<sld><cSld><spTree><sp><spPr><noFill/></spPr></sp></spTree></cSld></sld>"#;
const PRESENTATION: &str = r#"<presentation xmlns:r="rels"><sldIdLst><sldId id="1" r:id="first"/><sldId id="2" r:id="second"/></sldIdLst><sldSz cx="1600000" cy="900000"/></presentation>"#;
const DRAWING: &str = r#"<sldLayout><cSld><spTree><grpSp><grpSpPr><xfrm>
<off x="800000" y="0"/><ext cx="800000" cy="900000"/><chOff x="0" y="0"/><chExt cx="100" cy="100"/>
</xfrm></grpSpPr><sp><spPr><xfrm><off x="0" y="0"/><ext cx="100" cy="100"/></xfrm>
<custGeom><pathLst><path w="100" h="100"><moveTo><pt x="0" y="0"/></moveTo><lnTo><pt x="100" y="0"/></lnTo><lnTo><pt x="0" y="100"/></lnTo><close/></path></pathLst></custGeom>
<solidFill><srgbClr val="FC4218"/></solidFill></spPr></sp></grpSp></spTree></cSld></sldLayout>"#;

fn deck(target: &str) -> Option<OfficeSummary> {
    let f = tempfile::tempfile().unwrap();
    let mut file = ZipWriter::new(f);
    let rel =
        format!(r#"<Relationships><Relationship Id="rId1" Target="{target}"/></Relationships>"#);
    for (name, data) in [
        ("ppt/presentation.xml", PRESENTATION),
        (
            "ppt/_rels/presentation.xml.rels",
            r#"<Relationships><Relationship Id="first" Target="slides/slide8.xml"/><Relationship Id="second" Target="slides/slide1.xml"/></Relationships>"#,
        ),
        ("ppt/slides/slide1.xml", "<sld><t>Second page</t></sld>"),
        ("ppt/slides/slide8.xml", PAGE),
        ("ppt/slides/_rels/slide8.xml.rels", &rel),
        ("ppt/slideLayouts/slideLayout7.xml", DRAWING),
    ] {
        file.start_file(name, SimpleFileOptions::default()).unwrap();
        file.write_all(data.as_bytes()).unwrap();
    }
    let mut archive = zip_content::archive_file(file.finish().unwrap(), 2 << 20).unwrap();
    summary(&mut archive, &AtomicBool::new(false))
}

#[test]
fn actual_layout_paths_follow_presentation_order_and_group_coordinates() {
    let s = deck("../slideLayouts/slideLayout7.xml").unwrap();
    assert_eq!(s.label, "Slide layout");
    let picture = s.thumbnail.unwrap();
    assert_eq!((picture.width, picture.height), (256, 144));
    let pixel = |x: usize, y: usize| &picture.premultiplied_rgba[(x + y * 256) * 4..][..4];
    assert_eq!(pixel(30, 20), [255; 4]);
    assert_eq!(pixel(145, 15), [252, 66, 24, 255]);
    assert_eq!(pixel(240, 120), [255; 4]);
}

#[test]
fn unknown_external_or_traversing_parts_fall_back_to_actual_text() {
    for target in [
        "https://example.invalid/slide.xml",
        "../slideLayouts/../../part.xml",
        r#"../slideLayouts/slideLayout7.xml" TargetMode="External"#,
    ] {
        let s = deck(target).unwrap();
        assert!(s.thumbnail.is_none());
        assert_eq!(s.excerpt, "Second page");
    }
}
