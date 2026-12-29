//! Associate the native Pikchr renderer's actual shapes with their source.
//! The studio receives numeric SVG marks. Macro expansion, evaluation and
//! placement stay inside the renderer worker.
use pikchr_rs::{grammar::DocumentParser, lexer, obj::PObj, pik::Pik};
pub use pikchr_rs::{
    lexer::atof,
    obj::Class,
    token::{Kw, Token},
    value::lookup_color,
};
use std::fmt::Write;

pub const PREFIX: &str = "clip-pikchr-";
pub const UNITS_PER_INCH: f32 = 144.;

/// Lex only flat source, before any definitions could expand. The renderer's
/// tokenizer reports byte offsets and handles units, escapes and continuations.
pub fn tokens(input: &str) -> Result<Vec<Token>, String> {
    if input.len() > 256 * 1024 || input.contains('\0') {
        return Err("This drawing exceeds the editable source limits.".into());
    }
    if input.contains("define") && input.contains('{') {
        return Err("Use Source to edit Pikchr macros.".into());
    }
    let tokens = lexer::tokenize(input).map_err(|e| format!("{} near byte {}", e.message, e.at))?;
    if tokens.len() > 32_768 {
        return Err("This drawing has too many tokens for interactive editing.".into());
    }
    Ok(tokens.into_iter().map(|(_, token, _)| token).collect())
}

pub(super) fn svg(source: &str) -> Result<String, String> {
    let input = source.trim_start_matches('\u{feff}');
    let svg = match marked(input, source.len() - input.len()) {
        Some(svg) => svg,
        None => pikchr_rs::pikchr(
            input,
            pikchr_rs::PikchrFlags {
                plaintext_errors: true,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?,
    };
    Ok(xml_labels(svg))
}

// Pikchr targets inline HTML, where named references such as &lambda;
// are legal. Expand them once in the output, keeping XML metacharacters
// escaped. Rewriting the input would invalidate source ranges.
fn xml_labels(svg: String) -> String {
    if !svg.contains('&') {
        return svg;
    }
    let mut xml = String::with_capacity(svg.len());
    for part in svg.split_inclusive(';') {
        if let Some(at) = part.rfind('&')
            && part.ends_with(';')
            && let Some(bytes) = htmlize::ENTITIES.get(&part.as_bytes()[at..])
            && let Ok(value) = std::str::from_utf8(bytes)
        {
            xml.push_str(&part[..at]);
            xml.push_str(&quick_xml::escape::escape(value));
        } else {
            xml.push_str(part);
        }
    }
    xml
}

// A final, invisible, named point supplies the transformed origin through
// Pikchr's label diagnostics. Invisible objects have no footprint. Emit this
// after all authored statements and discard the entire diagnostic layer.
const PROBE: &str =
    "\ndebug=1; debug_label_color=1; layer=2147483646; ClipOrigin: dot invis at (0,0)\n";

fn marked(input: &str, base: usize) -> Option<String> {
    let stream = tokens(input).ok()?;
    if stream.iter().any(|token| {
        matches!(token, Token::Lb(_) | Token::Rb(_))
            || matches!(
                token.tok().text.as_str(),
                "debug" | "debug_label_color" | "ClipOrigin"
            )
    }) {
        return None;
    }
    let mut ctx = Pik::new(input, false);
    let authored = stream.into_iter().map(|token| {
        let (a, b) = token.span();
        (a, token, b)
    });
    let trailer = lexer::tokenize(PROBE).ok()?;
    DocumentParser::new()
        .parse(&mut ctx, authored.chain(trailer).map(Ok))
        .ok()?;
    if ctx.err.is_some() || !(2..=4097).contains(&ctx.objects.len()) {
        return None;
    }
    let (probe, objects) = ctx.objects.split_last()?;
    if probe.name.as_deref() != Some("ClipOrigin") || probe.sw >= 0. {
        return None;
    }
    let mut visible: Vec<_> = objects.iter().filter(|obj| obj.i_layer >= 0).collect();
    visible.sort_by_key(|obj| obj.i_layer);
    if visible.last()?.i_layer > probe.i_layer {
        return None;
    }
    annotate(ctx.output(), &visible, base)
}

fn page(rendered: &str, header: &str) -> Option<String> {
    let width = header
        .split_once("viewBox=\"0 0 ")?
        .1
        .split_once(' ')?
        .0
        .parse::<f32>()
        .ok()?;
    let probe = rendered.rsplit_once("<circle cx=\"")?.1;
    let (x, tail) = probe.split_once("\" cy=\"")?;
    let y = tail.split_once('"')?.0;
    let (x, y) = (x.parse::<f32>().ok()?, y.parse::<f32>().ok()?);
    let mut svg = String::with_capacity(rendered.len());
    write!(svg, "{header}<g id=\"{PREFIX}plane_{x}_{y}_{width}\">").ok()?;
    Some(svg)
}

fn annotate(rendered: &str, objects: &[&PObj], base: usize) -> Option<String> {
    let mut parts = rendered.split("<!-- ");
    let header = parts.next()?;
    let mut svg = page(rendered, header)?;
    for (order, obj) in objects.iter().enumerate() {
        let body = parts.next()?.split_once(" -->\n")?.1;
        if body.trim().is_empty() {
            continue;
        }
        let (a, b) = obj.err_span;
        let (x, y) = (obj.pt_at.x as f32, obj.pt_at.y as f32);
        let (w, h) = (obj.w as f32, obj.h as f32);
        write!(
            svg,
            "<g id=\"{PREFIX}object_{}_{}_{order}_{x}_{y}_{w}_{h}\">{body}</g>",
            base + a,
            base + b
        )
        .ok()?;
    }
    if !parts.next()?.starts_with("ClipOrigin: dot ") || parts.next().is_some() {
        return None;
    }
    svg.push_str("</g></svg>\n");
    Some(svg)
}

#[cfg(test)]
mod tests {
    use super::super::{ImagePolicy, figure::Mark, rasterize_svg, retained, svg_document};
    use super::*;

    #[test]
    fn named_label_references_stay_text_and_preserve_xml_escapes() {
        let svg = svg(r#"box "&lambda;&sup1; &lt;safe&gt; &amp;lambda;""#).unwrap();
        let tree = svg_document(&svg).unwrap();
        assert!(
            tree.descendants()
                .filter_map(|n| n.text())
                .any(|s| s == "λ¹\u{a0}<safe>\u{a0}&lambda;")
        );
        assert!(!tree.descendants().any(|node| node.has_tag_name("safe")));
    }

    #[test]
    fn authored_weight_and_slant_change_the_native_glyphs() {
        use little_clip_core::diagram::Format;
        let render = |style| {
            super::super::render_inline(
                Format::Pikchr,
                &format!(r#"box width 2 height 1 "Typeface" {style}"#),
                None,
            )
            .unwrap()
            .png
        };
        let regular = render("");
        let bold = render("bold");
        let italic = render("italic");
        assert_ne!(regular, bold);
        assert_ne!(regular, italic);
        assert_ne!(bold, italic);
    }

    #[test]
    fn preserve_pixels_and_locations_through_outlining() {
        for input in [
            "box \"Source\"; arrow; box \"Preview\"",
            "P: box at (12,44) \"Hé--lo\"\r\nQ: cylinder at (14,45)\r\narrow from P to Q chop",
            "scale=1.7; A: box \"A\"; B: circle \"A\" behind A; arrow from A to B chop",
            "line from (-2,1) to (3,2) then down 1; move; \"only text\"",
        ] {
            let marked = svg(input).unwrap();
            assert!(!marked.contains("ClipOrigin") && !marked.contains("<!--"));
            let reference = pikchr_rs::pikchr(input, Default::default()).unwrap();
            let render = |s| rasterize_svg(s, true, ImagePolicy::Block).unwrap();
            let output = render(marked);
            assert!(output.png == render(reference).png, "{input}");
            let xml = svg_document(&output.svg).unwrap();
            let prepared = retained::prepare_preview(&output.svg).unwrap();
            let mut count = 0;
            for id in xml.descendants().filter_map(|n| n.attribute("id")) {
                if let Some(Mark::Object { span, .. }) = Mark::read(id) {
                    assert!(
                        Class::from_name(&input[span.clone()]).is_some()
                            || input[span].starts_with('"')
                    );
                    assert!(prepared.tree.node_by_id(id).is_some());
                    count += 1;
                }
            }
            assert!(
                count >= 2,
                "{input} {}",
                output.svg.chars().take(280).collect::<String>()
            );
        }
    }

    #[test]
    fn byte_spans_follow_original_order_even_across_layers() {
        let input =
            "\u{feff}# private\r\nA: file \"Étape\"; B: circle behind A; arrow from A to B chop";
        let marked = svg(input).unwrap();
        assert!(!marked.contains("private"));
        let xml = svg_document(&marked).unwrap();
        let keys: Vec<_> = xml
            .descendants()
            .filter_map(|n| match Mark::read(n.attribute("id")?)? {
                Mark::Object { span, .. } => Some(&input[span]),
                _ => None,
            })
            .collect();
        assert_eq!(keys, ["circle", "file", "arrow"]);
    }

    #[test]
    fn preserve_diagnostics_and_skip_macro_or_debug_frames() {
        for input in [
            "debug=1; box",
            "define greet { box \"Test\" }\ngreet",
            "[box; arrow; circle]",
            "box at invalid nonsense",
        ] {
            assert_eq!(
                svg(input),
                pikchr_rs::pikchr(input, Default::default()).map_err(|e| e.to_string())
            );
        }
        assert!(tokens("🙂").is_err());
    }
}
