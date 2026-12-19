//! Common file and clipboard identities. File-based transfers may be
//! larger than the bounded native clipboard transport.
use crate::{mask::Mask, relay::polarized::PolarMask};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Field,
    Mask,
    Stokes,
    LightField,
    Capture,
    Bench,
}

impl Media {
    pub fn for_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "lscfield" => Some(Self::Field),
            "lscmask" => Some(Self::Mask),
            "lscstokes" => Some(Self::Stokes),
            "lsclight" => Some(Self::LightField),
            "lsccapture" => Some(Self::Capture),
            "lscbench" => Some(Self::Bench),
            _ => None,
        }
    }

    /// Name, native MIME type, and maximum clipboard bytes.
    pub fn details(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Field => ("field", "application/x-lsc-optical-field", 64 << 20),
            Self::Mask => (
                "mask",
                "application/x-lsc-fourier-mask",
                super::MaskFile::LIMIT,
            ),
            Self::LightField => ("light field", "application/x-lsc-light-field", 128 << 20),
            Self::Bench => ("project", "application/x-lsc-optical-bench", 128 << 20),
            Self::Capture => (
                "capture",
                "application/x-lsc-polarimetric-capture",
                128 << 20,
            ),
            Self::Stokes => ("Stokes map", "application/x-lsc-stokes-rgb", 128 << 20),
        }
    }
}

/// Version 1 is a scalar drawing. Version 2 binds the same physical
/// drawing to its polarization response. Illumination and detection
/// settings belong to the receiving instrument.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    version: u8,
    pub mask: Mask,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pupil: Option<PolarMask>,
}
impl Drawing {
    pub const LIMIT: usize = 1024 * 1024;

    pub fn new(mask: Mask, pupil: Option<PolarMask>) -> Self {
        Self {
            version: if pupil.is_some() { 2 } else { 1 },
            mask,
            pupil,
        }
    }
    pub(super) fn valid(&self) -> bool {
        self.mask.valid()
            && match (self.version, self.pupil) {
                (1, None) => true,
                (2, Some(pupil)) => pupil.valid(),
                _ => false,
            }
    }
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > Self::LIMIT {
            return Err("Mask drawings are limited to 1 MiB.".into());
        }
        let doc: Self = serde_json::from_slice(bytes).map_err(|e| format!("Invalid mask · {e}"))?;
        if !doc.valid() {
            return Err("Unsupported mask version, dimensions or drawing count.".into());
        }
        Ok(doc)
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > Self::LIMIT || !self.valid() {
            return Err("Check mask dimensions and drawing limits before saving.".into());
        }
        Ok(bytes)
    }
}
