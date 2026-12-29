//! Text metrics and glyph masks for the isolated Vega interpreter. The
//! synthetic canvas accepts only text, a font, and finite drawing coordinates.
use crate::diagram::{ImagePolicy, fonts, parse_svg};
use rquickjs::{Ctx, Exception, Function, TypedArray};
use serde::Deserialize;
use std::{cell::Cell, fmt::Write};

const PIXEL_LIMIT: u32 = 2048;
const TOTAL_PIXELS: u64 = 16 * 1024 * 1024;
const TEXT_BYTES: usize = 8192;
const PLAN_BYTES: usize = 512 * 1024;

#[derive(Deserialize)]
struct Plan {
    width: u32,
    height: u32,
    runs: Vec<GlyphRun>,
}

#[derive(Deserialize)]
struct GlyphRun {
    text: String,
    font: String,
    x: f64,
    y: f64,
    angle: f64,
    stroke: f64,
    centered: bool,
}

pub(super) fn install<'js>(context: &Ctx<'js>) -> rquickjs::Result<()> {
    let measurements = Cell::new(0);
    let measure = Function::new(
        context.clone(),
        move |ctx: Ctx<'js>, font: String, text: String| {
            measurements.set(measurements.get() + 1);
            if measurements.get() > 8192 {
                return Err(Exception::throw_message(
                    &ctx,
                    "Vega exceeded the text measurement budget",
                ));
            }
            measure_width(font, text).map_err(|error| Exception::throw_message(&ctx, &error))
        },
    )?;
    let pixels = Cell::new(0);
    let sprite = Function::new(context.clone(), move |ctx: Ctx<'js>, input: String| {
        let bytes =
            rasterize(&input, &pixels).map_err(|error| Exception::throw_message(&ctx, &error))?;
        TypedArray::<u8>::new(ctx, bytes)
    })?;
    context.globals().set("__clipVegaMeasure", measure)?;
    context.globals().set("__clipVegaSprite", sprite)?;
    Ok(())
}

fn measure_width(font: String, text: String) -> Result<f32, String> {
    if text.is_empty() {
        return Ok(0.0);
    }
    let run = GlyphRun {
        text,
        font,
        x: 0.0,
        y: 0.0,
        angle: 0.0,
        stroke: 0.0,
        centered: false,
    };
    let mut svg = svg_root(1, 1);
    run.write_svg(&mut svg)?;
    svg.push_str("</svg>");
    let tree = parse_svg(&svg, fonts::metric_fonts(), "Arimo", ImagePolicy::Block)?.0;
    Ok(tree
        .root()
        .abs_bounding_box()
        .map_or(0.0, |box_| box_.width()))
}

fn rasterize(input: &str, budget: &Cell<u64>) -> Result<Vec<u8>, String> {
    if input.len() > PLAN_BYTES {
        return Err("Vega word-cloud glyph plan exceeds 512 KiB".into());
    }
    let plan: Plan = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let pixels = u64::from(plan.width) * u64::from(plan.height);
    let remaining = budget
        .get()
        .checked_add(pixels)
        .ok_or("Vega canvas allocation overflow")?;
    if plan.width > PIXEL_LIMIT
        || plan.height > PIXEL_LIMIT
        || pixels == 0
        || remaining > TOTAL_PIXELS
        || plan.runs.len() > 4096
    {
        return Err("Vega word-cloud glyph masks exceed the canvas budget".into());
    }
    budget.set(remaining);
    let mut svg = svg_root(plan.width, plan.height);
    for run in plan.runs {
        run.write_svg(&mut svg)?;
    }
    svg.push_str("</svg>");
    let tree = parse_svg(&svg, fonts::metric_fonts(), "Arimo", ImagePolicy::Block)?.0;
    let mut pixmap = tiny_skia::Pixmap::new(plan.width, plan.height)
        .ok_or("Could not allocate a Vega glyph mask")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap.take())
}

impl GlyphRun {
    fn write_svg(&self, svg: &mut String) -> Result<(), String> {
        if self.text.len() > TEXT_BYTES
            || self.font.len() > 512
            || ![self.x, self.y, self.angle]
                .iter()
                .all(|n| n.is_finite() && n.abs() <= 8192.)
            || !(0.0..=128.0).contains(&self.stroke)
        {
            return Err("Vega glyph metrics exceed the preview budget".into());
        }
        let mut size = 11.0;
        let mut weight = "normal";
        let mut style = "normal";
        let mut family = "Arimo";
        let mut fields = self.font.splitn(2, "px");
        if let (Some(properties), Some(name)) = (fields.next(), fields.next()) {
            family = name.trim();
            let mut parts = properties.split_whitespace();
            size = parts
                .next_back()
                .and_then(|size| size.parse::<f64>().ok())
                .unwrap_or(11.0);
            for part in parts {
                match part {
                    "italic" | "oblique" => style = part,
                    "bold" | "bolder" | "lighter" | "100" | "200" | "300" | "400" | "500"
                    | "600" | "700" | "800" | "900" => weight = part,
                    _ => {}
                }
            }
        }
        if !(0.0..=512.0).contains(&size) {
            return Err("Vega glyph sizes must be at most 512 pixels".into());
        }
        let family = quick_xml::escape::escape(family);
        let text = quick_xml::escape::escape(&self.text);
        let anchor = if self.centered { "middle" } else { "start" };
        let stroke = self.stroke;
        let (x, y, angle) = (self.x, self.y, self.angle);
        write!(svg, r#"<text xml:space="preserve" transform="translate({x} {y}) rotate({angle})" text-anchor="{anchor}" font-family="{family}" font-size="{size}" font-style="{style}" font-weight="{weight}" fill="red" stroke="red" stroke-width="{stroke}" stroke-linejoin="round">{text}</text>"#)
            .map_err(|error| error.to_string())
    }
}

fn svg_root(width: u32, height: u32) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">"#)
}
