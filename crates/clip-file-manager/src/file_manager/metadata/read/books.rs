//! Reading order, inventory and saved text layers on the admitted file.
use super::{Field, Input, Summary};
pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let check_text = input.wants(&[Field::TextLayer]);
    let Input {
        entry,
        file,
        cancel,
        ext,
        ..
    } = input;
    let path = &entry.path;
    match ext {
        "pdf" => {
            let metadata = little_clip_core::pdf::pdf_info_from_file(
                file.try_clone().map_err(|e| e.to_string())?,
                cancel,
            )?;
            out.text(Field::Title, metadata.title.unwrap_or_default());
            out.text(Field::Author, metadata.author.unwrap_or_default());
            out.number(Field::Pages, metadata.page_count);
        }
        "xps" | "oxps" | "djv" | "djvu" => {
            out.number(
                Field::Pages,
                clip_file_formats::inspection::paging::page_count(file, ext, cancel)?,
            );
        }
        "epub" | "fb2" => {
            let metadata =
                clip_file_formats::ebook::metadata_from_file(file, ext == "fb2", cancel)?;
            publication(metadata, out);
        }
        "cbz" | "cbt" | "cbr" | "cb7" => {
            let (pages, record) = crate::file_manager::ebook::comic_inventory(file, path, cancel)?;
            out.number(Field::Pages, pages);
            if let Some(bytes) = record {
                comic(&bytes, out);
            }
        }
        _ if little_clip_core::notebook::is_candidate_path(path) => {
            let metadata = little_clip_core::notebook::inspect(path, cancel)?;
            out.number(Field::Pages, metadata.pages.len());
        }
        _ => {}
    }
    if check_text
        && let Some(pages) = out.count(Field::Pages)
        && let Some(found) =
            clip_file_formats::inspection::paging::text_layer(file, ext, pages as usize, cancel)
    {
        out.flag(Field::TextLayer, found);
    }
    Ok(())
}

fn publication(metadata: clip_file_formats::ebook::Metadata, out: &mut Summary) {
    out.text(Field::Title, metadata.title);
    out.text(Field::Author, metadata.authors.join("; "));
    out.text(Field::Language, metadata.language.unwrap_or_default());
    out.text(Field::Publisher, metadata.publisher.unwrap_or_default());
    out.text(Field::BookId, metadata.identifier.unwrap_or_default());
    for (field, value) in [
        (Field::Chapters, metadata.chapters),
        (Field::Illustrations, metadata.images),
        (Field::TocDepth, metadata.toc_depth),
    ] {
        if let Some(n) = value {
            out.number(field, n);
        }
    }
}

fn comic(bytes: &[u8], out: &mut Summary) {
    let options = roxmltree::ParsingOptions {
        nodes_limit: 16384,
        ..Default::default()
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else {
        return;
    };
    let info = doc.root_element();
    if !info.has_tag_name("ComicInfo") {
        return;
    }
    for (field, name) in [
        (Field::Title, "Title"),
        (Field::Series, "Series"),
        (Field::Issue, "Number"),
        (Field::ComicVolume, "Volume"),
        (Field::Author, "Writer"),
        (Field::Writer, "Writer"),
        (Field::Penciller, "Penciller"),
        (Field::Colorist, "Colorist"),
        (Field::Letterer, "Letterer"),
        (Field::CoverArtist, "CoverArtist"),
        (Field::Imprint, "Imprint"),
        (Field::AgeRating, "AgeRating"),
        (Field::Publisher, "Publisher"),
        (Field::Language, "LanguageISO"),
    ] {
        let Some(value) = info
            .children()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| n.text())
            .map(str::trim)
        else {
            continue;
        };
        if matches!(field, Field::Issue | Field::ComicVolume)
            && let Ok(n) = value.parse::<f64>()
            && n.is_finite()
        {
            if field != Field::ComicVolume || n >= 0. {
                out.measurement(field, n, value.into());
            }
        } else {
            out.text(field, value);
        }
    }
}
