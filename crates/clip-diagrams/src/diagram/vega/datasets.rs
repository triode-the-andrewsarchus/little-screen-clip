//! Read-only data packaged with the Vega example charts. A URL is an exact
//! catalog key, never passed to a filesystem or network resolver.
use rquickjs::{Ctx, Exception, Function};
use std::{cell::Cell, rc::Rc};

const ROOTS: &[&str] = &[
    "data/",
    "./data/",
    "https://vega.github.io/vega-datasets/data/",
    "https://cdn.jsdelivr.net/npm/vega-datasets@3.3.1/data/",
];

macro_rules! catalog {
    ($($name:literal),* $(,)?) => {
        &[$(($name,include_bytes!(concat!("../../../../../vendor/vega-datasets/data/",$name,".zst")) as &[u8])),*]
    }
}

const EXAMPLES: &[(&str, &[u8])] = catalog![
    "airports.csv",
    "annual-precip.json",
    "cars.json",
    "flights-200k.json",
    "flights-airport.csv",
    "unemployment.tsv",
    "us-10m.json",
    "volcano.json",
    "world-110m.json",
];

pub(super) fn filename(key: &str) -> Option<&str> {
    ROOTS.iter().find_map(|prefix| key.strip_prefix(prefix))
}

fn lookup(key: &str) -> Option<&'static [u8]> {
    let name = filename(key)?;
    EXAMPLES
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, bytes)| *bytes)
}

pub(super) fn install<'js>(
    context: &Ctx<'js>,
    deadline: Rc<super::super::script::Deadline>,
) -> rquickjs::Result<()> {
    let remaining = Cell::new(12 * 1024 * 1024);
    let read = Function::new(
        context.clone(),
        move |ctx: Ctx<'js>, key: String| -> rquickjs::Result<Option<String>> {
            let Some(data) = lookup(&key) else {
                return Ok(None);
            };
            let raw = zstd::bulk::decompress(data, remaining.get()).map_err(|_| {
                Exception::throw_message(
                    &ctx,
                    "Vega example data exceeds the offline catalog budget",
                )
            })?;
            remaining.set(remaining.get() - raw.len());
            let text = String::from_utf8(raw)
                .map_err(|_| Exception::throw_message(&ctx, "Invalid bundled Vega data"))?;
            deadline.record_bundled_table(text.len());
            Ok(Some(text))
        },
    )?;
    context.globals().set("__clipVegaData", read)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_is_exact_and_never_resolves_arbitrary_basenames() {
        for root in ROOTS {
            assert!(lookup(&format!("{root}cars.json")).is_some());
        }
        for key in [
            "../data/cars.json",
            "data/%63ars.json",
            "data/../cars.json",
            "file:///data/cars.json",
            "https://example.invalid/data/cars.json",
            "data/cars.json?foo",
            "data/unlisted.csv",
            "data/cars.json\0",
        ] {
            assert!(lookup(key).is_none(), "{key}");
        }
    }
    #[test]
    fn offline_samples_reach_the_canonical_loader_with_visible_provenance() {
        let source = r#"{"data":{"url":"data/cars.json"},"mark":"bar","encoding":{"x":{"field":"Origin","type":"nominal"},"y":{"aggregate":"count","type":"quantitative"}}}"#;
        let (svg, warnings) = super::super::svg(source, true).unwrap();
        assert!(svg.contains("<path"));
        assert!(warnings.iter().any(|w| w.contains("cars.json")));
        let forbidden =
            r#"{"marks":[{"type":"image","encode":{"enter":{"url":{"value":"data/cars.json"}}}}]}"#;
        assert!(super::super::svg(forbidden, false).is_err());
    }
}
