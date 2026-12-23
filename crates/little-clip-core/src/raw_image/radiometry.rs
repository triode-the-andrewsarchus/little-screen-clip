//! A measurement-oriented RAW decode. Keep camera channels linear and defer
//! white balance and conversion to working RGB until after fusion.

use super::{decode_options, open_sensor};
use flashraw::{
    BlackLevel, Demosaic, OutputFormat, RawPixelData, SampleFormat, SensorLayout, WhiteLevel,
    low_level::core::{PixelData, RawImage},
    process::{self, DevelopParams},
};
use image::{DynamicImage, GrayImage, Luma, Rgb32FImage, metadata::Orientation};
use std::sync::atomic::{AtomicBool, Ordering};

/// Capture settings used to validate and scale an exposure bracket.
#[derive(Debug, Clone, PartialEq)]
pub struct BracketInfo {
    /// Camera identity reported by the file.
    pub camera: String,
    /// Camera body serial number, when available.
    pub serial: Option<String>,
    /// Shutter duration in seconds.
    pub seconds: Option<f64>,
    /// ISO speed at capture.
    pub iso: Option<u32>,
    /// Lens aperture as an f-number.
    pub aperture: Option<f32>,
    /// Lens focal length in millimetres.
    pub focal_length: Option<f32>,
    /// Dimensions of the default crop before orientation.
    pub size: [u32; 2],
    /// Whether EXIF reports firing the flash.
    pub flash: bool,
}

/// Oriented linear camera RGB and a same-grid mask of sensor saturation.
pub struct BracketFrame {
    /// Demosaiced camera channels with unit white balance.
    pub camera_rgb: Rgb32FImage,
    /// 255 when a contributing sensor sample is saturated.
    pub saturated: GrayImage,
    /// Linear transform to sRGB, including as-shot white balance.
    pub to_rgb: [[f32; 3]; 3],
}

/// Inspect a RAW bracket input without developing its pixels.
///
/// # Errors
/// Returns an error if the input exceeds RAW limits or lacks supported sensor data.
pub fn bracket_info(bytes: &[u8]) -> Result<BracketInfo, String> {
    let raw = open_sensor(bytes)?;
    let info = checked_sensor(&raw)?;
    let metadata = raw.metadata();
    let settings = &metadata.exposure;
    Ok(BracketInfo {
        camera: format!("{} {}", metadata.canonical_make, metadata.canonical_model),
        serial: metadata.serial.clone(),
        seconds: settings.exposure_time.filter(|v| v.is_finite() && *v > 0.),
        iso: settings.iso,
        aperture: settings.f_number,
        focal_length: settings.focal_length,
        size: [info.crop.width, info.crop.height],
        flash: settings.flash.is_some_and(|flag| flag & 1 != 0),
    })
}

fn checked_sensor<'a>(raw: &'a flashraw::FlashRaw<'_>) -> Result<&'a flashraw::FrameInfo, String> {
    let info = raw.frame_info();
    if info.sample_format != SampleFormat::U16
        || info.cpp != 1
        || !matches!(
            info.layout,
            SensorLayout::Bayer | SensorLayout::XTrans | SensorLayout::Monochrome
        )
        || info
            .cfa
            .is_some_and(|cfa| cfa.four_colour_order().is_some())
    {
        return Err("Select an original integer Bayer, X-Trans or monochrome RAW exposure.".into());
    }
    Ok(info)
}

/// Develop one validated bracket exposure with a linear, local demosaic.
///
/// # Errors
/// Returns an error for incompatible, oversized or corrupt inputs, or cancellation.
pub fn bracket_frame(bytes: &[u8], cancel: &AtomicBool) -> Result<BracketFrame, String> {
    let raw = open_sensor(bytes)?;
    let mut info = checked_sensor(&raw)?.clone();
    // Optical black measurement and native per-site calibration are handled by
    // FlashRaw. Skip opcodes so lens gain cannot be mistaken for sensor clipping.
    let frame = raw
        .decode(flashraw::DecodeOptions {
            apply_opcodes: false,
            ..decode_options(OutputFormat::NormalizedF32)
        })
        .map_err(|e| format!("Failed to decode RAW measurements: {e}"))?;
    let RawPixelData::F32(samples) = frame.data else {
        return Err("Expected normalized sensor samples.".into());
    };
    let crop = frame.crop;
    let sensor = RawImage {
        width: frame.width,
        height: frame.height,
        cpp: frame.cpp,
        data: PixelData::F32(samples),
        float_max: None,
    };
    let saturated = saturation_mask(&sensor, crop, cancel)?;
    let mut params = DevelopParams::new(&info, Demosaic::Bilinear, crop);
    let to_rgb = params
        .cam_to_rgb
        .map(|row| std::array::from_fn(|i| row[i] * params.wb[i]));
    // The sensor buffer has already been normalized. Use the same demosaic
    // kernel with unit calibration and color conversion to retain camera RGB.
    info.black_level = BlackLevel::uniform(0.);
    info.white_level = WhiteLevel::uniform(1);
    params.wb = [1.; 4];
    params.dm_wb = [1.; 4];
    params.cam_to_rgb = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let developed = process::develop(&sensor, &info, (0, 0), &params, false)
        .map_err(|e| format!("Failed to demosaic RAW measurements: {e}"))?;
    let image = Rgb32FImage::from_raw(developed.width, developed.height, developed.rgb)
        .ok_or("RAW decoder returned an invalid measurement buffer")?;
    let mut rgb = DynamicImage::ImageRgb32F(image);
    let mut mask = DynamicImage::ImageLuma8(saturated);
    if let Some(orientation) = Orientation::from_exif(frame.orientation.exif() as u8) {
        rgb.apply_orientation(orientation);
        mask.apply_orientation(orientation);
    }
    Ok(BracketFrame {
        camera_rgb: rgb.into_rgb32f(),
        saturated: mask.into_luma8(),
        to_rgb,
    })
}

fn saturation_mask(
    sensor: &RawImage,
    crop: flashraw::Rect,
    cancel: &AtomicBool,
) -> Result<GrayImage, String> {
    let PixelData::F32(samples) = &sensor.data else {
        return Err("Expected floating-point sensor samples.".into());
    };
    let w = sensor.width as usize;
    let mut mask = GrayImage::new(crop.width, crop.height);
    // The bilinear demosaic uses the 3×3 photosite neighborhood, including
    // sites just outside the default crop.
    for (row, dst) in mask.rows_mut().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let y = row + crop.y as usize;
        let neighbors = [
            y.saturating_sub(1),
            y,
            (y + 1).min(sensor.height as usize - 1),
        ]
        .map(|r| &samples[r * w..][..w]);
        for (col, out) in dst.enumerate() {
            let x = col + crop.x as usize;
            let near_white = neighbors.iter().any(|r| {
                r[x.saturating_sub(1)..=(x + 1).min(w - 1)]
                    .iter()
                    .any(|v| *v >= 0.995)
            });
            *out = Luma([if near_white { 255 } else { 0 }]);
        }
    }
    Ok(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_uses_sensor_samples_including_neighbors_outside_the_crop() {
        let mut samples = vec![0.7; 36];
        samples[2 * 6 + 1] = 1.0;
        let sensor = RawImage {
            width: 6,
            height: 6,
            cpp: 1,
            data: PixelData::F32(samples),
            float_max: None,
        };
        let crop = flashraw::Rect::new(2, 2, 3, 3);
        let mask = saturation_mask(&sensor, crop, &false.into()).unwrap();
        assert_eq!(mask.into_raw(), [255, 0, 0, 255, 0, 0, 0, 0, 0]);
    }
}
