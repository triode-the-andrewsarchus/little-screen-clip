//! Page-local edits keep the container, unrelated pages and their packing
//! byte-identical. Both inflate and deflate run on the indexing queue.
use super::*;
use clip_diagrams::diagram::drawio_source::{decode_page, encode_page};

const EXPANDED_LIMIT: usize = 512 * 1024;

pub(in crate::text_editor::builder) struct Book {
    pages: Vec<Page>,
    at: usize,
}

struct Page {
    title: String,
    range: Span,
    plain: Option<String>,
    plan: Result<Layout, String>,
}

#[derive(Clone)]
pub(in crate::text_editor::builder) struct Region {
    at: usize,
    range: Span,
    packed: bool,
}

impl Region {
    pub fn install(&self, original: &str, draft: &str) -> Result<Arc<str>, String> {
        let body = if self.packed {
            encode_page(draft, EXPANDED_LIMIT).map_err(|e| e.to_string())?
        } else {
            draft.to_owned()
        };
        Ok(Arc::from(replace(original, self.range.clone(), &body)))
    }

    pub fn verify(&self, book: &mut Book) -> Result<(), String> {
        book.at = self.at;
        book.pages
            .get(self.at)
            .ok_or("This page is missing after the edit.")?
            .plan
            .as_ref()
            .map(|_| ())
            .map_err(Clone::clone)
    }
}

impl Page {
    fn read(s: &str, n: Node, index: usize, remaining: &mut usize) -> Result<Self, String> {
        let title = format!(
            "{} · {}",
            index + 1,
            short(n.attribute("name").unwrap_or("Page"), 30)
        );
        let range = start_end(s, n) + 1..end(s, n).ok_or("Empty diagram page.")?;
        let inner = &s[range.clone()];
        let start = range.start + inner.len() - inner.trim_start().len();
        let range = start..start + inner.trim().len();
        let body = &s[range.clone()];
        let plain = if body.starts_with('<') {
            None
        } else {
            let bytes =
                decode_page(body.as_bytes(), *remaining as u64).map_err(|e| e.to_string())?;
            Some(String::from_utf8(bytes).map_err(|e| e.to_string())?)
        };
        let xml = plain.as_deref().unwrap_or(body);
        *remaining = remaining
            .checked_sub(xml.len())
            .ok_or("Expanded pages exceed 512 KiB.")?;
        let plan = Layout::parse(Format::Drawio, xml);
        Ok(Self {
            title,
            range,
            plain,
            plan,
        })
    }
}

impl Book {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        if format == Format::Drawio {
            let doc = document(s)?;
            let root = doc.root_element();
            if root.has_tag_name("mxfile") {
                let mut remaining = EXPANDED_LIMIT;
                let mut pages = vec![];
                for n in root.children().filter(|n| n.has_tag_name("diagram")) {
                    if pages.len() == 16 {
                        return Err("Use up to 16 pages in the layout editor.".into());
                    }
                    let page = Page::read(s, n, pages.len(), &mut remaining)?;
                    pages.push(page);
                }
                let at = pages.iter().position(|p| p.plan.is_ok()).ok_or_else(|| {
                    pages
                        .first()
                        .and_then(|p| p.plan.as_ref().err())
                        .cloned()
                        .unwrap_or("This drawing has no pages.".into())
                })?;
                return Ok(Self { pages, at });
            }
        }
        let plan = Layout::parse(format, s)?;
        Ok(Self {
            pages: vec![Page {
                title: String::new(),
                range: 0..s.len(),
                plain: None,
                plan: Ok(plan),
            }],
            at: 0,
        })
    }

    pub fn current(&self) -> usize {
        self.at
    }

    pub fn choose(&mut self, at: usize) {
        if at < self.pages.len() {
            self.at = at
        }
    }

    pub fn selected(&self) -> Option<Pick> {
        self.pages[self.at].plan.as_ref().ok()?.selected
    }

    pub fn region(&self) -> Option<Region> {
        let page = &self.pages[self.at];
        if page.title.is_empty() {
            return None;
        }
        Some(Region {
            at: self.at,
            range: page.range.clone(),
            packed: page.plain.is_some(),
        })
    }

    pub fn restore(&mut self, previous: &Self) {
        if let (Ok(next), Ok(old)) = (
            &mut self.pages[self.at].plan,
            &previous.pages[previous.at].plan,
        ) {
            next.restore(old);
        }
    }

    pub fn cancel(&mut self) {
        if let Ok(plan) = &mut self.pages[self.at].plan {
            plan.cancel()
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        if self.pages.len() > 1 {
            let mut at = self.at;
            ui.horizontal_wrapped(|ui| {
                ui.label("Page");
                egui::ComboBox::from_id_salt("mxpage")
                    .width(176.)
                    .selected_text(&self.pages[at].title)
                    .show_ui(ui, |ui| {
                        for (i, page) in self.pages.iter().enumerate() {
                            ui.selectable_value(&mut at, i, &page.title);
                        }
                    });
                ui.small("Rendered shows all pages");
            });
            if at != self.at {
                self.cancel();
                self.at = at;
                view.reset();
            }
        }
        let page = &mut self.pages[self.at];
        let xml = page.plain.as_deref().unwrap_or(&s[page.range.clone()]);
        match &mut page.plan {
            Ok(plan) => plan.show(ui, xml, p, view).filter(|next| next != xml),
            Err(message) => {
                ui.label(message.as_str());
                None
            }
        }
    }

    pub fn properties(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        reveal: &mut Option<Span>,
    ) -> Option<String> {
        let page = &mut self.pages[self.at];
        let plan = page.plan.as_mut().ok()?;
        let xml = page.plain.as_deref().unwrap_or(&s[page.range.clone()]);
        let line = page.plain.is_none().then_some((s, page.range.start));
        plan.properties(ui, xml, p, reveal, line)
            .filter(|next| next != xml)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_editor::builder::tests::render;
    const SAMPLE: &str = include_str!("../../../../../../docs/examples/diagrams/pipeline.drawio");

    #[test]
    fn mixed_pages_with_the_same_ids_pack_only_the_selected_diagram() {
        let xml = SAMPLE.split_once("<mxGraphModel>").unwrap().1;
        let model = format!(
            "<mxGraphModel>{}</mxGraphModel>",
            xml.split_once("</mxGraphModel>").unwrap().0
        );
        let packed = encode_page(&model, 4096).unwrap();
        let file = SAMPLE.replace(
            "</mxfile>",
            &format!("\n<diagram name='Second'>  {packed}\r\n</diagram></mxfile>"),
        );
        for at in [0, 1] {
            let mut book = Book::parse(Format::Drawio, &file).unwrap();
            book.choose(at);
            assert_eq!(book.pages.len(), 2);
            let region = book.region().unwrap();
            assert_eq!(region.packed, at == 1);
            let page = &book.pages[at];
            let plan = page.plan.as_ref().unwrap();
            let edited = plan
                .rename(&model, Pick::Port(0.into()), "Revised & λ")
                .unwrap();
            let next = region.install(&file, &edited).unwrap();
            let mut after = Book::parse(Format::Drawio, &next).unwrap();
            region.verify(&mut after).unwrap();
            assert_eq!(after.at, at);
            let selected = &after.pages[at];
            assert_eq!(
                selected.plan.as_ref().unwrap().shapes[0].caption.value,
                "Revised & λ"
            );
            assert_eq!(selected.plain.is_some(), at == 1);
            assert_eq!(
                replace(&next, selected.range.clone(), &file[page.range.clone()]),
                file
            );
            assert_eq!(
                after.pages[1 - at].plan.as_ref().unwrap().shapes[0]
                    .caption
                    .value,
                "Source"
            );
            render(Format::Drawio, &next);
        }
    }
}
