//! Perceptual image comparison engine.
//!
//! Provides multithreaded YIQ-space perceptual image comparison (compatible with ODiff/pixelmatch),
//! producing difference masks, dimmed overlays with highlighted diff pixels, and diff percentage metrics.

use image::{ImageBuffer, RgbaImage};
use std::path::Path;

/// Errors that can occur during image diff decoding and comparison.
#[derive(Debug, thiserror::Error)]
pub enum ImageDiffError {
    /// Failed to decode image buffer.
    #[error("Failed to decode image: {0}")]
    DecodeError(#[from] image::ImageError),
    /// File I/O failure while reading image from disk.
    #[error("Failed to read file '{0}': {1}")]
    IoError(String, std::io::Error),
    /// Image data was empty or invalid format.
    #[error("Unsupported or empty image data")]
    EmptyData,
    /// SVG rendering failed (e.g. rsvg-convert missing or invalid SVG markup).
    #[error("Failed to render SVG vector data: {0}. Ensure 'rsvg-convert' (librsvg) is installed.")]
    SvgRenderError(String),
    /// The comparison canvas cannot align unequal aspect ratios.
    #[error("Image aspect ratios do not match ({} × {} vs {} × {})", .0.0, .0.1, .1.0, .1.1)]
    AspectRatioMismatch((u32, u32), (u32, u32)),
    /// An RGBA buffer does not match its dimensions.
    #[error("Invalid RGBA buffer or dimensions")]
    InvalidRgba,
    /// The comparison canvas exceeds the shared raster budget.
    #[error("Image comparison canvas exceeds the raster budget")]
    CanvasTooLarge,
    /// The configured perceptual tolerance is outside its supported range.
    #[error("Image comparison threshold must be between 0 and 1")]
    InvalidThreshold,
}

/// Configuration options for perceptual image comparison.
#[derive(Debug, Clone)]
pub struct ImageDiffOptions {
    /// Perceptual difference threshold in range 0.0 .. 1.0 (default 0.1, matching ODiff).
    pub threshold: f32,
    /// RGBA color used to highlight differing pixels (default: [255, 0, 0, 255] bright red).
    pub diff_color: [u8; 4],
    /// Whether to generate the black-background diff mask (matching ODiff demo).
    pub output_mask: bool,
    /// Whether to generate the dimmed base overlay with glowing diff pixels.
    pub output_overlay: bool,
}

impl Default for ImageDiffOptions {
    fn default() -> Self {
        Self {
            threshold: 0.1,
            diff_color: [255, 0, 0, 255],
            output_mask: true,
            output_overlay: true,
        }
    }
}

impl ImageDiffOptions {
    fn validate(&self) -> Result<(), ImageDiffError> {
        if !(0.0..=1.0).contains(&self.threshold) {
            return Err(ImageDiffError::InvalidThreshold);
        }
        Ok(())
    }
}

fn rgba_len(width: u32, height: u32) -> Result<usize, ImageDiffError> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(ImageDiffError::CanvasTooLarge)
}

fn canvas_len(width: u32, height: u32) -> Result<usize, ImageDiffError> {
    let size = rgba_len(width, height)?;
    let limits = little_clip_core::item::raster_preview_limits();
    if limits
        .max_alloc
        .is_some_and(|maximum| size as u64 > maximum)
    {
        return Err(ImageDiffError::CanvasTooLarge);
    }
    Ok(size)
}

/// Results of a perceptual image comparison.
#[derive(Debug, Clone)]
pub struct ImageDiffResult {
    /// Comparison canvas width in pixels.
    pub width: u32,
    /// Comparison canvas height in pixels.
    pub height: u32,
    /// Total number of differing pixels detected.
    pub diff_count: usize,
    /// Total pixels evaluated across width × height.
    pub total_pixels: usize,
    /// Percentage of differing pixels (0.0 to 100.0).
    pub diff_percentage: f64,
    /// True if both images have identical dimensions and zero differing pixels.
    pub is_identical: bool,
    /// Raw RGBA bytes for base image.
    pub base_rgba: Vec<u8>,
    /// Raw RGBA bytes for comparison image.
    pub comp_rgba: Vec<u8>,
    /// Raw RGBA bytes for diff mask (black background with diff color markers).
    pub mask_rgba: Vec<u8>,
    /// Raw RGBA bytes for dimmed overlay with diff highlights.
    pub overlay_rgba: Vec<u8>,
}

impl ImageDiffResult {
    /// Encodes the diff mask image (black background + red diff pixels) as PNG bytes
    pub fn encode_mask_png(&self) -> Result<Vec<u8>, image::ImageError> {
        let img: RgbaImage = ImageBuffer::from_raw(self.width, self.height, self.mask_rgba.clone())
            .ok_or_else(|| {
                image::ImageError::Parameter(image::error::ParameterError::from_kind(
                    image::error::ParameterErrorKind::DimensionMismatch,
                ))
            })?;
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png)?;
        Ok(buf.into_inner())
    }

    /// Encodes the diff overlay image (dimmed base + red diff pixels) as PNG bytes
    pub fn encode_overlay_png(&self) -> Result<Vec<u8>, image::ImageError> {
        let img: RgbaImage =
            ImageBuffer::from_raw(self.width, self.height, self.overlay_rgba.clone()).ok_or_else(
                || {
                    image::ImageError::Parameter(image::error::ParameterError::from_kind(
                        image::error::ParameterErrorKind::DimensionMismatch,
                    ))
                },
            )?;
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png)?;
        Ok(buf.into_inner())
    }
}

/// Writes diff highlight color into mask and overlay buffers at `idx`.
#[inline(always)]
fn write_diff_pixel(
    m_chunk: &mut [u8],
    o_chunk: &mut [u8],
    idx: usize,
    diff_r: u8,
    diff_g: u8,
    diff_b: u8,
    diff_a: u8,
) {
    m_chunk[idx] = diff_r;
    m_chunk[idx + 1] = diff_g;
    m_chunk[idx + 2] = diff_b;
    m_chunk[idx + 3] = diff_a;

    o_chunk[idx] = diff_r;
    o_chunk[idx + 1] = diff_g;
    o_chunk[idx + 2] = diff_b;
    o_chunk[idx + 3] = diff_a;
}

/// Writes matching pixel as black in mask and dimmed grayscale in overlay at `idx`.
#[inline(always)]
fn write_identical_pixel(m_chunk: &mut [u8], o_chunk: &mut [u8], idx: usize, r: u8, g: u8, b: u8) {
    m_chunk[idx] = 0;
    m_chunk[idx + 1] = 0;
    m_chunk[idx + 2] = 0;
    m_chunk[idx + 3] = 255;

    let gray = ((0.299 * (r as f32) + 0.587 * (g as f32) + 0.114 * (b as f32)) * 0.45) as u8;
    o_chunk[idx] = gray;
    o_chunk[idx + 1] = gray;
    o_chunk[idx + 2] = gray;
    o_chunk[idx + 3] = 255;
}

/// Computes the perceptual difference between two RGBA images using the NTSC YIQ color space
/// (matching ODiff and pixelmatch algorithms), accelerated across all CPU cores.
pub fn compare_rgba_images(
    base: &RgbaImage,
    comp: &RgbaImage,
    options: &ImageDiffOptions,
) -> Result<ImageDiffResult, ImageDiffError> {
    options.validate()?;
    let (w1, h1) = base.dimensions();
    let (w2, h2) = comp.dimensions();

    let width = w1.max(w2);
    let height = h1.max(h2);
    let buf_len = canvas_len(width, height)?;
    let total_pixels = buf_len / 4;

    if total_pixels == 0 {
        return Ok(ImageDiffResult {
            width: 0,
            height: 0,
            diff_count: 0,
            total_pixels: 0,
            diff_percentage: 0.0,
            is_identical: true,
            base_rgba: Vec::new(),
            comp_rgba: Vec::new(),
            mask_rgba: Vec::new(),
            overlay_rgba: Vec::new(),
        });
    }

    let threshold_sq = options.threshold * options.threshold;

    let diff_r = options.diff_color[0];
    let diff_g = options.diff_color[1];
    let diff_b = options.diff_color[2];
    let diff_a = options.diff_color[3];

    let same_dimensions = w1 == w2 && h1 == h2;

    let (base_rgba, comp_rgba, mask_rgba, overlay_rgba, diff_count) = if same_dimensions {
        let base_raw = &base.as_raw()[..buf_len];
        let comp_raw = &comp.as_raw()[..buf_len];

        let base_rgba = base_raw.to_vec();
        let comp_rgba = comp_raw.to_vec();
        let mut mask_rgba = vec![0u8; buf_len];
        let mut overlay_rgba = vec![0u8; buf_len];

        let num_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(height as usize)
            .max(1);

        let rows_per_thread = (height as usize).div_ceil(num_threads);

        let diff_count = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(num_threads);

            let mask_chunks: Vec<&mut [u8]> = mask_rgba
                .chunks_mut(rows_per_thread * width as usize * 4)
                .collect();
            let overlay_chunks: Vec<&mut [u8]> = overlay_rgba
                .chunks_mut(rows_per_thread * width as usize * 4)
                .collect();

            for (i, (m_chunk, o_chunk)) in mask_chunks.into_iter().zip(overlay_chunks).enumerate() {
                let start_row = i * rows_per_thread;
                let start_byte = start_row * width as usize * 4;
                let len = m_chunk.len();
                let b_chunk = &base_raw[start_byte..start_byte + len];
                let c_chunk = &comp_raw[start_byte..start_byte + len];

                handles.push(s.spawn(move || {
                    let mut local_diff = 0usize;
                    let num_pixels = len / 4;

                    for p in 0..num_pixels {
                        let idx = p * 4;
                        let b = &b_chunk[idx..idx + 4];
                        let c = &c_chunk[idx..idx + 4];

                        let is_diff = is_pixel_different_fast(b, c, threshold_sq);
                        if is_diff {
                            local_diff += 1;
                            write_diff_pixel(m_chunk, o_chunk, idx, diff_r, diff_g, diff_b, diff_a);
                        } else {
                            write_identical_pixel(m_chunk, o_chunk, idx, b[0], b[1], b[2]);
                        }
                    }

                    local_diff
                }));
            }

            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .sum::<usize>()
        });

        (base_rgba, comp_rgba, mask_rgba, overlay_rgba, diff_count)
    } else {
        // Dimension mismatch fallback: normalized grid with bounds checking
        let mut base_rgba = vec![0u8; buf_len];
        let mut comp_rgba = vec![0u8; buf_len];
        let mut mask_rgba = vec![0u8; buf_len];
        let mut overlay_rgba = vec![0u8; buf_len];

        let num_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(height as usize)
            .max(1);

        let rows_per_thread = (height as usize).div_ceil(num_threads);

        let diff_count = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(num_threads);

            let base_chunks = base_rgba.chunks_mut(rows_per_thread * width as usize * 4);
            let comp_chunks = comp_rgba.chunks_mut(rows_per_thread * width as usize * 4);
            let mask_chunks = mask_rgba.chunks_mut(rows_per_thread * width as usize * 4);
            let overlay_chunks = overlay_rgba.chunks_mut(rows_per_thread * width as usize * 4);

            let zipped = base_chunks
                .zip(comp_chunks)
                .zip(mask_chunks)
                .zip(overlay_chunks);

            for (i, (((b_chunk, c_chunk), m_chunk), o_chunk)) in zipped.enumerate() {
                let start_row = (i * rows_per_thread) as u32;
                let end_row = ((i + 1) * rows_per_thread as usize).min(height as usize) as u32;

                handles.push(s.spawn(move || {
                    let mut local_diff = 0usize;

                    for y in start_row..end_row {
                        let row_offset = (y - start_row) as usize * width as usize * 4;

                        for x in 0..width {
                            let idx = row_offset + x as usize * 4;

                            let p1 = if x < w1 && y < h1 {
                                Some(base.get_pixel(x, y))
                            } else {
                                None
                            };

                            let p2 = if x < w2 && y < h2 {
                                Some(comp.get_pixel(x, y))
                            } else {
                                None
                            };

                            if let Some(pix) = p1 {
                                b_chunk[idx] = pix[0];
                                b_chunk[idx + 1] = pix[1];
                                b_chunk[idx + 2] = pix[2];
                                b_chunk[idx + 3] = pix[3];
                            }

                            if let Some(pix) = p2 {
                                c_chunk[idx] = pix[0];
                                c_chunk[idx + 1] = pix[1];
                                c_chunk[idx + 2] = pix[2];
                                c_chunk[idx + 3] = pix[3];
                            }

                            let is_different = match (p1, p2) {
                                (Some(b), Some(c)) => {
                                    is_pixel_different_fast(&b.0, &c.0, threshold_sq)
                                }
                                _ => true,
                            };

                            if is_different {
                                local_diff += 1;
                                write_diff_pixel(
                                    m_chunk, o_chunk, idx, diff_r, diff_g, diff_b, diff_a,
                                );
                            } else if let Some(b) = p1 {
                                write_identical_pixel(m_chunk, o_chunk, idx, b[0], b[1], b[2]);
                            } else {
                                m_chunk[idx] = 0;
                                m_chunk[idx + 1] = 0;
                                m_chunk[idx + 2] = 0;
                                m_chunk[idx + 3] = 255;

                                o_chunk[idx] = 15;
                                o_chunk[idx + 1] = 15;
                                o_chunk[idx + 2] = 15;
                                o_chunk[idx + 3] = 255;
                            }
                        }
                    }

                    local_diff
                }));
            }

            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .sum::<usize>()
        });

        (base_rgba, comp_rgba, mask_rgba, overlay_rgba, diff_count)
    };

    let diff_percentage = if total_pixels > 0 {
        (diff_count as f64 / total_pixels as f64) * 100.0
    } else {
        0.0
    };

    let is_identical = diff_count == 0 && w1 == w2 && h1 == h2;

    Ok(ImageDiffResult {
        width,
        height,
        diff_count,
        total_pixels,
        diff_percentage,
        is_identical,
        base_rgba,
        comp_rgba,
        mask_rgba,
        overlay_rgba,
    })
}

/// Computes perceptual color delta between two RGBA pixels in YIQ space.
/// Optimized with 32-bit equality check, zero-allocation opaque fast-path, and SIMD-friendly vector operations.
#[inline(always)]
fn is_pixel_different_fast(b: &[u8], c: &[u8], threshold_sq: f32) -> bool {
    let u1 = u32::from_ne_bytes([b[0], b[1], b[2], b[3]]);
    let u2 = u32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
    if u1 == u2 {
        return false;
    }

    if b[3] == 0 && c[3] == 0 {
        return false;
    }

    if b[3] == 255 && c[3] == 255 {
        // Fast-path for opaque pixels (common case)
        let dr = (b[0] as f32 - c[0] as f32) * (1.0 / 255.0);
        let dg = (b[1] as f32 - c[1] as f32) * (1.0 / 255.0);
        let db = (b[2] as f32 - c[2] as f32) * (1.0 / 255.0);

        let dy = 0.298_895_3 * dr + 0.586_622_5 * dg + 0.11448223 * db;
        let di = 0.59597799 * dr - 0.274_176_1 * dg - 0.321_801_9 * db;
        let dq = 0.21147017 * dr - 0.522_617_1 * dg + 0.31114694 * db;

        let delta = 0.5053 * (dy * dy) + 0.299 * (di * di) + 0.1957 * (dq * dq);
        return delta > threshold_sq;
    }

    let a1 = b[3] as f32 / 255.0;
    let a2 = c[3] as f32 / 255.0;

    let delta_a = (a1 - a2).abs();
    if delta_a * delta_a > threshold_sq {
        return true;
    }

    let r1 = ((b[0] as f32 / 255.0) * a1) + (1.0 - a1);
    let g1 = ((b[1] as f32 / 255.0) * a1) + (1.0 - a1);
    let b1_c = ((b[2] as f32 / 255.0) * a1) + (1.0 - a1);

    let r2 = ((c[0] as f32 / 255.0) * a2) + (1.0 - a2);
    let g2 = ((c[1] as f32 / 255.0) * a2) + (1.0 - a2);
    let b2_c = ((c[2] as f32 / 255.0) * a2) + (1.0 - a2);

    let y1 = 0.298_895_3 * r1 + 0.586_622_5 * g1 + 0.11448223 * b1_c;
    let i1 = 0.59597799 * r1 - 0.274_176_1 * g1 - 0.321_801_9 * b1_c;
    let q1 = 0.21147017 * r1 - 0.522_617_1 * g1 + 0.31114694 * b1_c;

    let y2 = 0.298_895_3 * r2 + 0.586_622_5 * g2 + 0.11448223 * b2_c;
    let i2 = 0.59597799 * r2 - 0.274_176_1 * g2 - 0.321_801_9 * b2_c;
    let q2 = 0.21147017 * r2 - 0.522_617_1 * g2 + 0.31114694 * b2_c;

    let dy = y1 - y2;
    let di = i1 - i2;
    let dq = q1 - q2;

    let delta = 0.5053 * (dy * dy) + 0.299 * (di * di) + 0.1957 * (dq * dq);
    delta > threshold_sq
}

/// Decodes image bytes into an `RgbaImage`, supporting SVG rendering via rsvg-convert fallback.
pub fn load_rgba_from_bytes(bytes: &[u8]) -> Result<RgbaImage, ImageDiffError> {
    load_rgba_with_mime(bytes, None)
}

fn load_rgba_with_mime(bytes: &[u8], mime: Option<&str>) -> Result<RgbaImage, ImageDiffError> {
    if bytes.is_empty() {
        return Err(ImageDiffError::EmptyData);
    }

    if let Ok(dyn_img) =
        little_clip_core::item::image_reader(bytes, mime).and_then(|reader| reader.decode())
    {
        return Ok(dyn_img.into_rgba8());
    }

    if let Ok(source) = little_clip_core::svg_image::document(bytes) {
        return little_clip_core::svg_image::render_rgba(
            &source,
            None,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .map_err(ImageDiffError::SvgRenderError);
    }

    Err(ImageDiffError::DecodeError(image::ImageError::Decoding(
        image::error::DecodingError::new(
            image::error::ImageFormatHint::Unknown,
            "Failed to decode image from memory",
        ),
    )))
}

/// Loads an `RgbaImage` from a filesystem path.
pub fn load_rgba_from_path(path: &Path) -> Result<RgbaImage, ImageDiffError> {
    let bytes = little_clip_core::kernel_interface::read_content(path)
        .map_err(|e| ImageDiffError::IoError(path.display().to_string(), e))?;
    let mime = little_clip_core::item::guess_image_mime(path);
    load_rgba_with_mime(&bytes, Some(&mime))
}

/// Compares two images provided as byte slices (PNG, JPEG, WebP, BMP, SVG).
pub fn compare_image_bytes(
    base_bytes: &[u8],
    comp_bytes: &[u8],
    options: &ImageDiffOptions,
) -> Result<ImageDiffResult, ImageDiffError> {
    compare_image_bytes_with_mime(base_bytes, None, comp_bytes, None, options)
}

/// Compares images with MIME hints for formats without signatures, such as TGA.
pub fn compare_image_bytes_with_mime(
    base_bytes: &[u8],
    base_mime: Option<&str>,
    comp_bytes: &[u8],
    comp_mime: Option<&str>,
    options: &ImageDiffOptions,
) -> Result<ImageDiffResult, ImageDiffError> {
    options.validate()?;
    let [base, comp] = decode_pair(base_bytes, base_mime, comp_bytes, comp_mime)?;
    compare_rgba_images(&base, &comp, options)
}

/// Compares same-ratio images on the larger decoded pixel grid.
///
/// Returns the result and the original decoded dimensions in operand order.
///
/// # Errors
///
/// Returns an error if either image cannot be decoded or the aspect ratios differ.
pub fn compare_aligned_image_bytes(
    base_bytes: &[u8],
    base_mime: Option<&str>,
    comp_bytes: &[u8],
    comp_mime: Option<&str>,
    options: &ImageDiffOptions,
) -> Result<(ImageDiffResult, [(u32, u32); 2]), ImageDiffError> {
    options.validate()?;
    let [mut base, mut comp] =
        decode_aspect_matched_images(base_bytes, base_mime, comp_bytes, comp_mime)?;
    let [a, b] = [base.dimensions(), comp.dimensions()];
    let (width, height) = a.max(b);
    canvas_len(width, height)?;
    match a.0.cmp(&b.0) {
        std::cmp::Ordering::Less => base = upscale(base, b),
        std::cmp::Ordering::Greater => comp = upscale(comp, a),
        std::cmp::Ordering::Equal => {}
    }
    Ok((compare_rgba_images(&base, &comp, options)?, [a, b]))
}

/// Decodes a pair with equal aspect ratios for display on a common canvas.
///
/// # Errors
///
/// Returns an error if either image cannot be decoded or the aspect ratios differ.
pub fn decode_aspect_matched_images(
    base_bytes: &[u8],
    base_mime: Option<&str>,
    comp_bytes: &[u8],
    comp_mime: Option<&str>,
) -> Result<[RgbaImage; 2], ImageDiffError> {
    let [base, comp] = decode_pair(base_bytes, base_mime, comp_bytes, comp_mime)?;
    let (a, b) = (base.dimensions(), comp.dimensions());
    if u64::from(a.0) * u64::from(b.1) != u64::from(b.0) * u64::from(a.1) {
        return Err(ImageDiffError::AspectRatioMismatch(a, b));
    }
    Ok([base, comp])
}

fn decode_pair(
    base_bytes: &[u8],
    base_mime: Option<&str>,
    comp_bytes: &[u8],
    comp_mime: Option<&str>,
) -> Result<[RgbaImage; 2], ImageDiffError> {
    if base_bytes.is_empty() || comp_bytes.is_empty() {
        return Err(ImageDiffError::EmptyData);
    }
    std::thread::scope(|s| {
        let base = s.spawn(|| load_rgba_with_mime(base_bytes, base_mime));
        let comp = load_rgba_with_mime(comp_bytes, comp_mime);
        Ok([base.join().unwrap()?, comp?])
    })
}

fn upscale(mut image: RgbaImage, (width, height): (u32, u32)) -> RgbaImage {
    // Interpolate in premultiplied alpha so hidden RGB cannot bleed into edges.
    let has_alpha = image.pixels().any(|p| p[3] < 255);
    if has_alpha {
        for pixel in image.pixels_mut() {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
    let mut resized =
        image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle);
    if has_alpha {
        for pixel in resized.pixels_mut().filter(|p| p[3] != 0) {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    resized
}

/// Downsamples an RGBA buffer so neither width nor height exceeds `max_dim`.
/// Uses direct nearest-neighbor resampling without intermediate buffer allocations.
pub fn downsample_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_dim: u32,
) -> Result<(u32, u32, Vec<u8>), ImageDiffError> {
    if width == 0 || height == 0 || max_dim == 0 || rgba_len(width, height)? != rgba.len() {
        return Err(ImageDiffError::InvalidRgba);
    }
    if width <= max_dim && height <= max_dim {
        canvas_len(width, height)?;
        return Ok((width, height, rgba.to_vec()));
    }

    let scale = f64::from(max_dim) / f64::from(width.max(height));
    let new_w = ((f64::from(width) * scale).round() as u32).clamp(1, max_dim);
    let new_h = ((f64::from(height) * scale).round() as u32).clamp(1, max_dim);

    let mut out = vec![0u8; canvas_len(new_w, new_h)?];
    let x_scale = width as f64 / new_w as f64;
    let y_scale = height as f64 / new_h as f64;

    for dy in 0..new_h {
        let sy = ((dy as f64 + 0.5) * y_scale).floor() as u32;
        let sy = sy.min(height - 1);
        let src_row = sy as usize * width as usize * 4;
        let dst_row = dy as usize * new_w as usize * 4;

        for dx in 0..new_w {
            let sx = ((dx as f64 + 0.5) * x_scale).floor() as u32;
            let sx = sx.min(width - 1);
            let s_idx = src_row + sx as usize * 4;
            let d_idx = dst_row + dx as usize * 4;

            out[d_idx..d_idx + 4].copy_from_slice(&rgba[s_idx..s_idx + 4]);
        }
    }

    Ok((new_w, new_h, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn invalid_buffer_layouts_and_zero_downsample_dimensions_are_rejected() {
        assert!(matches!(
            downsample_rgba(2, 2, &[0; 15], 1),
            Err(ImageDiffError::InvalidRgba)
        ));
        assert!(matches!(
            downsample_rgba(2, 2, &[0; 16], 0),
            Err(ImageDiffError::InvalidRgba)
        ));
        assert!(matches!(
            downsample_rgba(u32::MAX, u32::MAX, &[], 1),
            Err(ImageDiffError::CanvasTooLarge)
        ));
        let (width, height, bytes) = downsample_rgba(2, 2, &[42; 16], 1).unwrap();
        assert_eq!((width, height, bytes), (1, 1, vec![42; 4]));
    }

    #[test]
    fn comparison_rejects_excessive_union_canvas_and_invalid_thresholds() {
        let horizontal = RgbaImage::new(16_384, 1);
        let vertical = RgbaImage::new(1, 16_384);
        assert!(matches!(
            compare_rgba_images(&horizontal, &vertical, &ImageDiffOptions::default()),
            Err(ImageDiffError::CanvasTooLarge),
        ));
        for threshold in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
            let options = ImageDiffOptions {
                threshold,
                ..Default::default()
            };
            assert!(matches!(
                compare_image_bytes(b"skip", b"skip", &options),
                Err(ImageDiffError::InvalidThreshold)
            ));
        }
    }

    #[test]
    fn aligned_compare_upscales_either_smaller_operand_across_formats() {
        let encode = |(w, h), format| {
            let image = image::RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
            let mut output = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(image)
                .write_to(&mut output, format)
                .unwrap();
            output.into_inner()
        };
        let png = encode((32, 24), image::ImageFormat::Png);
        let jpeg = encode((8, 6), image::ImageFormat::Jpeg);
        for (a, b, sizes) in [
            (
                (&jpeg, "image/jpeg"),
                (&png, "image/png"),
                [(8, 6), (32, 24)],
            ),
            (
                (&png, "image/png"),
                (&jpeg, "image/jpeg"),
                [(32, 24), (8, 6)],
            ),
        ] {
            let (result, dimensions) = compare_aligned_image_bytes(
                a.0,
                Some(a.1),
                b.0,
                Some(b.1),
                &ImageDiffOptions::default(),
            )
            .unwrap();
            assert_eq!(dimensions, sizes);
            assert_eq!((result.width, result.height), (32, 24));
            assert!(
                result.is_identical,
                "the entire common canvas should be white"
            );
        }

        let square = encode((12, 12), image::ImageFormat::Png);
        assert!(matches!(
            compare_aligned_image_bytes(&png, None, &square, None, &ImageDiffOptions::default()),
            Err(ImageDiffError::AspectRatioMismatch((32, 24), (12, 12)))
        ));
    }

    #[test]
    fn test_identical_images() {
        let mut base = RgbaImage::new(10, 10);
        for pixel in base.pixels_mut() {
            *pixel = Rgba([50, 100, 150, 255]);
        }
        let comp = base.clone();

        let res = compare_rgba_images(&base, &comp, &ImageDiffOptions::default()).unwrap();
        assert!(res.is_identical);
        assert_eq!(res.diff_count, 0);
        assert_eq!(res.diff_percentage, 0.0);
    }

    #[test]
    fn test_subtle_and_clear_differences() {
        let mut base = RgbaImage::new(20, 20);
        for pixel in base.pixels_mut() {
            *pixel = Rgba([30, 30, 30, 255]);
        }
        let mut comp = base.clone();

        // Alter 4 pixels in comp
        comp.put_pixel(5, 5, Rgba([255, 0, 0, 255]));
        comp.put_pixel(5, 6, Rgba([255, 0, 0, 255]));
        comp.put_pixel(6, 5, Rgba([255, 0, 0, 255]));
        comp.put_pixel(6, 6, Rgba([255, 0, 0, 255]));

        let res = compare_rgba_images(&base, &comp, &ImageDiffOptions::default()).unwrap();
        assert!(!res.is_identical);
        assert_eq!(res.diff_count, 4);
        assert_eq!(res.total_pixels, 400);
        assert_eq!(res.diff_percentage, 1.0);

        // Verify that diff mask has red pixel at (5, 5)
        let idx = ((5 * 20 + 5) * 4) as usize;
        assert_eq!(res.mask_rgba[idx], 255);
        assert_eq!(res.mask_rgba[idx + 1], 0);
        assert_eq!(res.mask_rgba[idx + 2], 0);

        // Verify that an unchanged pixel (0, 0) is black in mask
        assert_eq!(res.mask_rgba[0], 0);
        assert_eq!(res.mask_rgba[1], 0);
        assert_eq!(res.mask_rgba[2], 0);
        assert_eq!(res.mask_rgba[3], 255);
    }

    #[test]
    fn test_dimension_mismatch() {
        let base = RgbaImage::new(10, 10);
        let comp = RgbaImage::new(10, 15); // 5 rows larger

        let res = compare_rgba_images(&base, &comp, &ImageDiffOptions::default()).unwrap();
        assert!(!res.is_identical);
        assert_eq!(res.width, 10);
        assert_eq!(res.height, 15);
        assert_eq!(res.total_pixels, 150);
        // The 5 extra rows (50 pixels) must be diffed
        assert!(res.diff_count >= 50);
    }

    #[test]
    fn test_threshold_sensitivity() {
        let mut base = RgbaImage::new(1, 1);
        base.put_pixel(0, 0, Rgba([100, 100, 100, 255]));

        let mut comp = RgbaImage::new(1, 1);
        comp.put_pixel(0, 0, Rgba([102, 100, 100, 255])); // Tiny change

        // Strict threshold (0.01) detects tiny difference
        let strict = ImageDiffOptions {
            threshold: 0.001,
            ..Default::default()
        };
        let res_strict = compare_rgba_images(&base, &comp, &strict).unwrap();
        assert_eq!(res_strict.diff_count, 1);

        // Relaxed threshold (0.1) ignores tiny compression artifact
        let relaxed = ImageDiffOptions {
            threshold: 0.1,
            ..Default::default()
        };
        let res_relaxed = compare_rgba_images(&base, &comp, &relaxed).unwrap();
        assert_eq!(res_relaxed.diff_count, 0);
    }

    #[test]
    fn test_png_encoding_roundtrip() {
        let mut base = RgbaImage::new(4, 4);
        base.put_pixel(0, 0, Rgba([255, 255, 255, 255]));
        let comp = RgbaImage::new(4, 4);

        let res = compare_rgba_images(&base, &comp, &ImageDiffOptions::default()).unwrap();
        let mask_png = res.encode_mask_png().expect("mask png encoding");
        let overlay_png = res.encode_overlay_png().expect("overlay png encoding");

        assert!(!mask_png.is_empty());
        assert!(!overlay_png.is_empty());
        assert_eq!(&mask_png[1..4], b"PNG");
    }
}

#[cfg(test)]
mod svgz_tests {
    use super::*;
    #[test]
    fn compressed_and_plain_svg_use_the_same_comparison_pixels_and_guarded_paths() {
        if std::process::Command::new("rsvg-convert")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let compressed = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../little-clip-core/tests/fixtures/panels.svgz"
        ));
        let source = little_clip_core::svg_image::document(compressed).unwrap();
        let plain = load_rgba_from_bytes(&source).unwrap();
        let decoded = load_rgba_from_bytes(compressed).unwrap();
        assert_eq!(plain, decoded);
        assert_eq!(decoded.dimensions(), (64, 32));
        assert_eq!(decoded.get_pixel(0, 0).0, [30, 120, 210, 255]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vector.svgz");
        std::fs::write(&path, compressed).unwrap();
        assert_eq!(load_rgba_from_path(&path).unwrap(), decoded);
        #[cfg(target_os = "linux")]
        assert!(load_rgba_from_path(Path::new("/proc/self/status")).is_err());
    }
}
