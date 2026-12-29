//! Compose native D2 boards for the single-frame preview protocol. Each SVG
//! keeps its own viewport and a salted D2 ID namespace for vector zoom.
use super::{HEIGHT, Rendered, WIDTH, compatibility::Hints, render_board};
use crate::diagram::{ImagePolicy, MAX_SVG, engine_document, rasterize_svg, svg_viewbox};
use image::{ImageEncoder, RgbaImage, codecs::png::PngEncoder, imageops};
use std::fmt::Write;

const MAX_BOARDS: usize = 16;
const TITLE_HEIGHT: u32 = 28;
const GAP: u32 = 8;

pub(super) fn render(source: &str, hints: &Hints) -> Result<Rendered, String> {
    let mut targets = vec![None];
    if ["layers", "steps", "scenarios"]
        .iter()
        .any(|key| source.contains(key))
    {
        let boards = d2_rs_wasm::source_board_targets_native(source)?;
        if boards.len() >= MAX_BOARDS {
            return Err(format!(
                "A D2 preview can display up to {MAX_BOARDS} boards"
            ));
        }
        targets.extend(boards.into_iter().map(Some));
    }
    if targets.len() == 1 {
        return render_board(source, None, 0, hints, (WIDTH, HEIGHT));
    }

    let mut sheet = Sheet::new(targets.len());
    for (index, target) in targets.iter().enumerate() {
        let board = render_board(
            source,
            target.as_deref(),
            index,
            hints,
            (sheet.cell_width, sheet.cell_height - TITLE_HEIGHT),
        )?;
        sheet.place(index as u32, target.as_deref().unwrap_or("Root"), board)?;
    }
    sheet.finish()
}

struct Sheet {
    columns: u32,
    cell_width: u32,
    cell_height: u32,
    titles: String,
    planes: String,
    warnings: Vec<String>,
    tiles: Vec<(RgbaImage, u32, u32)>,
}

impl Sheet {
    fn new(count: usize) -> Self {
        let columns = match count {
            0..=4 => 2,
            5..=9 => 3,
            _ => 4,
        };
        let rows = count.div_ceil(columns) as u32;
        let columns = columns as u32;
        Self {
            columns,
            cell_width: (WIDTH - (columns + 1) * GAP) / columns,
            cell_height: (HEIGHT - (rows + 1) * GAP) / rows,
            titles: String::new(),
            planes: String::new(),
            warnings: Vec::new(),
            tiles: Vec::new(),
        }
    }

    fn place(&mut self, index: u32, title: &str, board: Rendered) -> Result<(), String> {
        let Self {
            cell_width,
            cell_height,
            columns,
            titles,
            planes,
            tiles,
            warnings,
        } = self;
        let (columns, cell_width, cell_height) = (*columns, *cell_width, *cell_height);
        let column = index % columns;
        let row = index / columns;
        let x = GAP + column * (cell_width + GAP);
        let y = GAP + row * (cell_height + GAP);
        let max_chars = (cell_width / 8).saturating_sub(3) as usize;
        let mut short: String = title.chars().take(max_chars).collect();
        if title.len() > short.len() {
            short.push('…');
        }
        let short = quick_xml::escape::escape(short);
        let title = quick_xml::escape::escape(title);
        writeln!(titles, concat!(
            "<g><title>{}</title><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"white\" stroke=\"#d3dae2\"/>",
            "<text x=\"{}\" y=\"{}\" fill=\"#22334d\" font-family=\"sans-serif\" font-size=\"15\">{}</text></g>"
        ),
            title, x, y, cell_width, cell_height,
            x + GAP,
            y + TITLE_HEIGHT - 8,
            short,
        ).map_err(|e| e.to_string())?;

        let document = engine_document(&board.svg)?;
        let root = document.root_element();
        let view = svg_viewbox(root)?.ok_or("A native D2 board has no viewBox")?;
        let scale = (cell_width as f32 / view.width())
            .min((cell_height - TITLE_HEIGHT) as f32 / view.height());
        let tile_width = (view.width() * scale).max(1.0) as u32;
        let tile_height = (view.height() * scale).max(1.0) as u32;
        let image_x = x + (cell_width - tile_width) / 2;
        let image_y = y + TITLE_HEIGHT + (cell_height - TITLE_HEIGHT - tile_height) / 2;
        let contents = root
            .first_child()
            .zip(root.last_child())
            .map_or("", |(first, last)| {
                &board.svg[first.range().start..last.range().end]
            });
        writeln!(planes, r#"<svg x="{image_x}" y="{image_y}" width="{tile_width}" height="{tile_height}" viewBox="{} {} {} {}">{contents}</svg>"#,
            view.x(), view.y(), view.width(), view.height(),
        ).map_err(|e| e.to_string())?;
        if titles.len() + planes.len() > MAX_SVG - 256 {
            return Err("Combined D2 boards exceed the preview SVG budget".into());
        }
        let image = decode_png(&board.png)?;
        let image = imageops::resize(
            &image,
            tile_width,
            tile_height,
            imageops::FilterType::Triangle,
        );
        tiles.push((image, image_x, image_y));
        for warning in board.warnings {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Rendered, String> {
        let Self {
            titles,
            planes,
            warnings,
            tiles,
            ..
        } = self;
        let (width, height) = (WIDTH, HEIGHT);
        let background = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">{titles}</svg>"#,
        );
        let mut frame = decode_png(&rasterize_svg(background, true, ImagePolicy::Block)?.png)?;
        for (tile, x, y) in tiles {
            imageops::overlay(&mut frame, &tile, x.into(), y.into());
        }
        let svg = format!(
            r#"<svg data-d2-boards="true" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="0 0 {width} {height}">{titles}{planes}</svg>"#
        );
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&frame, width, height, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(Rendered {
            svg,
            png,
            width,
            height,
            warnings,
            math: None,
            drawing: None,
            chart_frame: None,
        })
    }
}

fn decode_png(png: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map(|image| image.into_rgba8())
        .map_err(|e| e.to_string())
}
