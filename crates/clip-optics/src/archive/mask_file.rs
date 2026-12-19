//! Portable Fourier filters. Simple drawings retain their original JSON
//! format. An active bitmap adds a bounded binary layer in straight-alpha
//! RGBA8 so it can be reopened and edited without a referenced pathname.
use super::{
    Drawing,
    checked::{DIGEST, Format, verify},
};
use crate::mask::plate::Bitmap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};

const FORMAT: Format = Format {
    signature: b"LSCMSK03",
    max_header: Drawing::LIMIT,
};
const IMAGE_LIMIT: usize = 16_777_216;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaskFile {
    pub drawing: Drawing,
    pub image: Option<Bitmap>,
}

fn digest(data: &[u8], cancel: &AtomicBool) -> Result<Sha256, String> {
    let mut sha = Sha256::new();
    for block in data.chunks(1 << 18) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled mask transfer.".into());
        }
        sha.update(block);
    }
    Ok(sha)
}

impl MaskFile {
    /// The maximum includes the signature, header length and digest.
    pub const LIMIT: usize = 66 << 20;

    fn image_bytes(&self) -> Result<usize, String> {
        let image = self.image.ok_or("This mask is missing its image plate.")?;
        let [w, h] = image.size.map(|n| n as usize);
        if !self.drawing.valid() || !image.valid() || w.max(h) > 16384 || w * h > IMAGE_LIMIT {
            return Err(
                "Invalid mask or image plate. Use up to 16 megapixels and 16,384 pixels per edge."
                    .into(),
            );
        }
        Ok(w * h * 4)
    }

    pub fn encode(&self, rgba: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        if self.image.is_none() && rgba.is_empty() {
            return self.drawing.encode();
        }
        if self.image_bytes()? != rgba.len() {
            return Err("Mask dimensions and supplied image do not match.".into());
        }
        let mut out = FORMAT.prefix(self)?;
        out.try_reserve_exact(rgba.len() + DIGEST as usize)
            .map_err(|e| e.to_string())?;
        out.extend_from_slice(rgba);
        let hash = digest(&out, cancel)?;
        out.extend_from_slice(&hash.finalize());
        Ok(out)
    }

    /// Borrow the validated image bytes. The empty slice denotes a legacy
    /// scalar or Jones drawing without a raster layer.
    pub fn read<'a>(bytes: &'a [u8], cancel: &AtomicBool) -> Result<(Self, &'a [u8]), String> {
        if !bytes.starts_with(FORMAT.signature) {
            let drawing = Drawing::read(bytes)?;
            return Ok((
                Self {
                    drawing,
                    image: None,
                },
                &[],
            ));
        }
        let (file, prefix) = FORMAT.parse::<Self>(&mut &bytes[..], bytes.len() as u64)?;
        let end = prefix.len() + file.image_bytes()?;
        if end + DIGEST as usize != bytes.len() {
            return Err("Image plate size and mask file length disagree.".into());
        }
        verify(digest(&bytes[..end], cancel)?, &mut &bytes[end..])?;
        Ok((file, &bytes[prefix.len()..end]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mask::{
            Mask,
            plate::{ImageMask, Plate},
        },
        relay::polarized::PolarMask,
    };

    fn file() -> MaskFile {
        MaskFile {
            drawing: Drawing::new(Mask::default(), Some(PolarMask::default())),
            image: Some(Bitmap {
                size: [4, 3],
                mode: ImageMask::Delay,
                delay_nm: 127.5,
                plate: Some(Plate {
                    span_mm: 0.8231,
                    angle_deg: 17.,
                    ..Default::default()
                }),
            }),
        }
    }

    #[test]
    fn metadata_and_rgba_integrity_are_verified_before_opening_a_filter() {
        let doc = file();
        let bytes: Vec<_> = (0..48).map(|k| k * 5).collect();
        let mut out = doc.encode(&bytes, &false.into()).unwrap();
        let (read, layer) = MaskFile::read(&out, &false.into()).unwrap();
        assert_eq!(read, doc);
        assert_eq!(layer, bytes);
        assert!(MaskFile::read(&out[..out.len() - 1], &false.into()).is_err());
        assert!(MaskFile::read(&out, &true.into()).is_err());
        let tag = out.windows(5).position(|v| v == b"127.5").unwrap();
        for i in [tag + 2, out.len() - 36, out.len() - 1] {
            out[i] ^= 1;
            assert!(
                MaskFile::read(&out, &false.into())
                    .unwrap_err()
                    .contains("checksum")
            );
            out[i] ^= 1;
        }
        out[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(MaskFile::read(&out, &false.into()).is_err());
    }

    #[test]
    fn legacy_drawings_stay_byte_identical_and_cannot_hide_an_extra_image() {
        let mut doc = file();
        doc.image = None;
        let bytes = doc.encode(&[], &false.into()).unwrap();
        assert_eq!(bytes, doc.drawing.encode().unwrap());
        assert_eq!(
            MaskFile::read(&bytes, &false.into()).unwrap(),
            (doc.clone(), &[][..])
        );
        assert!(doc.encode(&[1], &false.into()).is_err());
        let mut doc = file();
        doc.image.as_mut().unwrap().size = [u32::MAX; 2];
        assert!(doc.encode(&[], &false.into()).is_err());
    }

    #[cfg(feature = "image-plates")]
    #[test]
    fn plate_coverage_and_wavelength_control_the_complex_transmission() {
        use crate::{C, field::Grid};
        let mut im = file().image.unwrap();
        im.plate = Some(Plate {
            span_mm: 0.4,
            ..Default::default()
        });
        im.delay_nm = 255.;
        let rgba = [255, 255, 255, 128].repeat(12);
        for nm in [512., 648.] {
            let grid = Grid::new(32, 0.02, nm).unwrap();
            let field = im.sample(&rgba, grid, &false.into()).unwrap();
            let center = field[16 * 32 + 16];
            let phase = std::f64::consts::TAU * 128. / nm;
            assert!((center - C::from_polar(1., phase)).norm() < 1e-6);
            assert!((field[0] - C::from(1.)).norm() < 1e-10);
            im.mode = ImageMask::Amplitude;
            let field = im.sample(&rgba, grid, &false.into()).unwrap();
            assert!((field[16 * 32 + 16] - C::from(128. / 255.)).norm() < 1e-6);
            im.mode = ImageMask::Delay;
        }
    }
}
