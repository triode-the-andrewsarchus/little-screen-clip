//! UTF-8 FictionBook 2, with inert markup and lazy local image decoding.
use super::{Block, Book, Chapter, Contents, Metadata, Node, Xml, text, xml};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{collections::BTreeMap, fs::File, io::Read};

const LIMIT: usize = 16 * 1024 * 1024;
const NS: &str = "http://www.gribuser.ru/xml/fictionbook/2.0";
const LINK: &str = "http://www.w3.org/1999/xlink";

pub(super) struct Content {
    pub sections: Vec<Vec<Block>>,
    images: BTreeMap<String, String>,
}

impl Content {
    pub fn image(&self, id: &str) -> Result<Vec<u8>, String> {
        let encoded = self.images.get(id).ok_or("Missing FictionBook image")?;
        STANDARD.decode(encoded).map_err(|e| e.to_string())
    }
}

fn document(bytes: &[u8]) -> Result<Xml<'_>, String> {
    if bytes.len() > LIMIT {
        return Err("FictionBook exceeds 16 MiB".into());
    }
    let document = xml(bytes)?;
    if !document.root_element().has_tag_name((NS, "FictionBook")) {
        return Err("Missing FictionBook 2 root".into());
    }
    Ok(document)
}

fn children<'a>(node: Node<'a, 'a>, tag: &'static str) -> impl Iterator<Item = Node<'a, 'a>> {
    node.children().filter(move |n| n.has_tag_name((NS, tag)))
}

fn info<'a>(document: &'a Xml<'a>) -> Result<Node<'a, 'a>, String> {
    children(document.root_element(), "description")
        .flat_map(|description| children(description, "title-info"))
        .next()
        .ok_or_else(|| "Missing FictionBook title information".into())
}

fn author(node: Node<'_, '_>) -> String {
    let name = ["first-name", "middle-name", "last-name"]
        .into_iter()
        .filter_map(|part| children(node, part).next())
        .map(text)
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        children(node, "nickname")
            .next()
            .map(text)
            .unwrap_or_default()
    } else {
        name
    }
}

fn metadata(node: Node<'_, '_>) -> Metadata {
    Metadata {
        title: children(node, "book-title")
            .next()
            .map(text)
            .unwrap_or_default(),
        language: children(node, "lang").next().map(text),
        authors: children(node, "author")
            .map(author)
            .filter(|s| !s.is_empty())
            .collect(),
        ..Default::default()
    }
}

pub(super) fn read_metadata(file: &File) -> Result<Metadata, String> {
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let document = document(&bytes)?;
    let root = document.root_element();
    let mut tags = metadata(info(&document)?);
    if let Some(print) = children(root, "description")
        .flat_map(|n| children(n, "publish-info"))
        .next()
    {
        tags.publisher = children(print, "publisher").next().map(text);
        tags.identifier = children(print, "isbn").next().map(text);
    }
    tags.chapters = Some(
        children(root, "body")
            .flat_map(|n| children(n, "section"))
            .count(),
    );
    tags.images = Some(
        children(root, "binary")
            .filter(|n| {
                n.attribute("content-type")
                    .is_some_and(|t| t.starts_with("image/"))
            })
            .count(),
    );
    Ok(tags)
}

fn local_image(node: Node<'_, '_>) -> Option<String> {
    node.attribute((LINK, "href"))
        .or_else(|| node.attribute("href"))?
        .strip_prefix('#')
        .filter(|id| !id.is_empty() && id.len() <= 1024)
        .map(str::to_owned)
}

fn images(root: Node<'_, '_>) -> Result<BTreeMap<String, String>, String> {
    let mut images = BTreeMap::new();
    for binary in children(root, "binary") {
        let Some(id) = binary
            .attribute("id")
            .filter(|id| !id.is_empty() && id.len() <= 1024)
        else {
            continue;
        };
        if !binary
            .attribute("content-type")
            .is_some_and(|mime| mime.starts_with("image/"))
        {
            continue;
        }
        let encoded = binary
            .children()
            .filter(Node::is_text)
            .filter_map(|node| node.text())
            .flat_map(str::chars)
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if images.insert(id.to_owned(), encoded).is_some() {
            return Err("Duplicate FictionBook image ID".into());
        }
    }
    Ok(images)
}

fn blocks(node: Node<'_, '_>, level: u8, output: &mut Vec<Block>) -> Result<(), String> {
    for child in node
        .children()
        .filter(|n| n.tag_name().namespace() == Some(NS))
    {
        if output.len() >= 4096 {
            return Err("FictionBook chapter exceeds 4,096 blocks".into());
        }
        match child.tag_name().name() {
            "title" | "subtitle" => output.push(Block::Heading(level.min(6), text(child))),
            "p" | "v" | "text-author" | "date" | "th" | "td" => {
                let value = text(child);
                if !value.is_empty() {
                    output.push(Block::Text(value));
                }
                for image in children(child, "image") {
                    add_image(image, output);
                }
            }
            "image" => add_image(child, output),
            "section" | "poem" | "stanza" | "epigraph" | "cite" | "annotation" | "table" | "tr" => {
                blocks(child, level + 1, output)?
            }
            _ => (),
        }
    }
    if output.len() > 4096 {
        return Err("FictionBook chapter exceeds 4,096 blocks".into());
    }
    Ok(())
}

fn add_image(image: Node<'_, '_>, output: &mut Vec<Block>) {
    if let Some(id) = local_image(image) {
        output.push(Block::Image(
            id,
            image.attribute("alt").unwrap_or_default().into(),
        ));
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Book, String> {
    let document = document(bytes)?;
    let root = document.root_element();
    let info = info(&document)?;
    let Metadata { title, authors, .. } = metadata(info);
    let images = images(root)?;
    let cover = children(info, "coverpage")
        .flat_map(|page| children(page, "image"))
        .find_map(local_image)
        .filter(|id| images.contains_key(id));
    let mut sections = Vec::new();
    let mut chapters = Vec::new();
    for section in children(root, "body").flat_map(|body| children(body, "section")) {
        if chapters.len() >= 4096 {
            return Err("FictionBook exceeds 4,096 chapters".into());
        }
        let mut content = Vec::new();
        blocks(section, 1, &mut content)?;
        let index = chapters.len() + 1;
        let title = children(section, "title")
            .next()
            .map(text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Section {index}"));
        chapters.push(Chapter {
            title,
            resource: index.to_string(),
        });
        sections.push(content);
    }
    if chapters.is_empty() {
        return Err("FictionBook has no reading sections".into());
    }
    Ok(Book {
        contents: Contents::Fiction(Content { sections, images }),
        title,
        authors,
        chapters,
        cover,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const BOOK: &[u8] = include_bytes!("../../tests/fixtures/harbor.fb2");

    #[test]
    fn reading_order_names_local_images_and_notes_survive() {
        let book = Book::fiction_book(BOOK).unwrap();
        assert_eq!(book.title, "Coast");
        assert_eq!(book.authors, ["Ada Bay"]);
        assert_eq!(book.chapters[1].title, "Notes");
        let art = book.image(book.cover.as_deref().unwrap()).unwrap();
        assert!(art.starts_with(b"\x89PNG"));
        assert_eq!(
            book.chapter(0).unwrap(),
            [
                Block::Heading(1, "Departure".into()),
                Block::Text("A small boat".into()),
                Block::Image("cover".into(), "Sun".into()),
                Block::Heading(2, "Harbor".into()),
                Block::Text("We arrived.".into())
            ]
        );
        assert!(book.chapter(2).is_err());
        assert!(book.image("https://example.invalid/cover").is_err());
    }

    #[test]
    fn impostors_missing_sections_and_duplicate_images_are_rejected() {
        let xml = std::str::from_utf8(BOOK).unwrap();
        for altered in [
            xml.replace(NS, "urn:test"),
            xml.replace("section", "foo"),
            xml.replace(
                "</FictionBook>",
                r#"<binary id="cover" content-type="image/png">QQ==</binary></FictionBook>"#,
            ),
        ] {
            assert!(Book::fiction_book(altered.as_bytes()).is_err());
        }
    }
}
