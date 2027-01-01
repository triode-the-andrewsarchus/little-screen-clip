use super::{File, OfficeProperties, xml, zip_content};

impl OfficeProperties {
    pub(super) fn presentation(&mut self, archive: &mut zip::ZipArchive<File>, ext: &str) -> bool {
        let (path, tag) = match ext {
            "key" => ("index.apxl", "slide"),
            "odp" | "otp" => ("content.xml", "page"),
            "pptx" | "ppsx" | "pptm" | "ppsm" | "potx" | "potm" => {
                self.powerpoint(archive);
                ("ppt/presentation.xml", "sldId")
            }
            _ => return false,
        };
        if let Ok(bytes) = zip_content::entry(archive, path, 1 << 20)
            && let Some(doc) = xml(&bytes)
        {
            let count = doc.descendants().filter(|n| n.has_tag_name(tag)).count();
            if count > 0 {
                self.slides.get_or_insert(count);
            }
            if tag == "page" {
                self.open_document(&doc)
            } else if tag == "sldId" {
                self.slide_size = doc
                    .descendants()
                    .find(|n| n.has_tag_name("sldSz"))
                    .and_then(|n| {
                        let w = n.attribute("cx")?.parse().ok()?;
                        let h = n.attribute("cy")?.parse().ok()?;
                        (w > 0 && h > 0).then_some((w, h))
                    })
            }
        }
        true
    }
    fn powerpoint(&mut self, archive: &mut zip::ZipArchive<File>) {
        if let Ok(bytes) = zip_content::entry(archive, "ppt/theme/theme1.xml", 256 << 10)
            && let Some(doc) = xml(&bytes)
        {
            self.theme = doc
                .root_element()
                .attribute("name")
                .map(super::super::compact);
        }
        let mut notes = 0;
        let mut media = 0;
        for path in archive.file_names().flatten() {
            if path.starts_with("ppt/notesSlides/notesSlide") && path.ends_with(".xml") {
                notes += 1;
            }
            if path.starts_with("ppt/media/")
                && let Some((_, ext)) = path.rsplit_once('.')
                && matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "mp3"
                        | "m4a"
                        | "aac"
                        | "wav"
                        | "wma"
                        | "ogg"
                        | "flac"
                        | "aiff"
                        | "mp4"
                        | "m4v"
                        | "mpg"
                        | "mpeg"
                        | "avi"
                        | "webm"
                        | "wmv"
                        | "mov"
                )
            {
                media += 1
            }
        }
        if self.notes.is_none() {
            self.notes = Some(notes)
        }
        if media > 0 {
            self.media = Some(media)
        }
    }
    fn open_document(&mut self, doc: &roxmltree::Document<'_>) {
        let mut hidden = 0;
        let mut notes = 0;
        for page in doc.descendants().filter(|n| n.has_tag_name("page")) {
            if page
                .attributes()
                .any(|a| a.name() == "visibility" && a.value() == "hidden")
            {
                hidden += 1
            }
            if page.children().any(|n| n.has_tag_name("notes")) {
                notes += 1
            }
            if self.theme.is_none() {
                self.theme = page
                    .attributes()
                    .find(|a| a.name() == "master-page-name")
                    .map(|a| super::super::compact(a.value()));
            }
        }
        self.notes = Some(notes);
        self.hidden_slides = Some(hidden);
    }
}

#[test]
fn saved_theme_ratio_and_notes_need_no_slide_rendering() {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    for (path, data) in [
        ("[Content_Types].xml", "<Types/>"),
        (
            "docProps/core.xml",
            r#"<properties><subject>Boats</subject><keywords>sea</keywords><created>2025-07-10T09:02:00Z</created><revision>11</revision></properties>"#,
        ),
        (
            "docProps/app.xml",
            r#"<p><HiddenSlides>1</HiddenSlides><TotalTime>25</TotalTime><Characters>10</Characters><CharactersWithSpaces>15</CharactersWithSpaces></p>"#,
        ),
        (
            "ppt/presentation.xml",
            r#"<p><sldId/><sldId/><sldSz cx="16000" cy="9000"/></p>"#,
        ),
        ("ppt/theme/theme1.xml", r#"<theme name="Water"/>"#),
        ("ppt/notesSlides/notesSlide2.xml", "<notes/>"),
        ("ppt/media/image1.png", ""),
        ("ppt/media/video1.mp4", ""),
        ("_xmlsignatures/sig1.xml", "<Signature/>"),
    ] {
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    let s = super::office_properties(&mut zip.finish().unwrap(), "pptx").unwrap();
    assert_eq!(
        (s.hidden_slides, s.slides, s.notes, s.media),
        (Some(1), Some(2), Some(1), Some(1))
    );
    assert_eq!(s.theme.as_deref(), Some("Water"));
    assert_eq!(s.slide_size, Some((16000, 9000)));
    assert_eq!(
        (s.chars, s.nonspace, s.revision, s.edit_seconds),
        (Some(15), Some(10), Some(11), Some(1500))
    );
    assert_eq!(s.signature_part, Some(true));
    assert_eq!(s.encrypted, Some(false));
    assert_eq!(s.subject.as_deref(), Some("Boats"));
}
