//! Common file and clipboard identities. File-based transfers may be
//! larger than the bounded native clipboard transport.
use crate::mask::Mask;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Field,
    Mask,
    Stokes,
}

impl Media {
    pub fn for_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "lscfield" => Some(Self::Field),
            "lscmask" => Some(Self::Mask),
            "lscstokes" => Some(Self::Stokes),
            _ => None,
        }
    }

    /// Name, native MIME type, and maximum clipboard bytes.
    pub fn details(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Field => ("field", "application/x-lsc-optical-field", 64 << 20),
            Self::Mask => ("mask", "application/x-lsc-fourier-mask", Drawing::LIMIT),
            Self::Stokes => ("Stokes map", "application/x-lsc-stokes-rgb", 128 << 20),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Drawing {
    pub version: u8,
    pub mask: Mask,
}
impl Drawing {
    pub const LIMIT: usize = 1024 * 1024;

    pub fn read(bytes: &[u8]) -> Result<Mask, String> {
        if bytes.len() > Self::LIMIT {
            return Err("Mask drawings are limited to 1 MiB.".into());
        }
        let doc: Self = serde_json::from_slice(bytes).map_err(|e| format!("Invalid mask · {e}"))?;
        if doc.version != 1 || !doc.mask.valid() {
            return Err("Unsupported mask version, dimensions or drawing count.".into());
        }
        Ok(doc.mask)
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > Self::LIMIT || self.version != 1 || !self.mask.valid() {
            return Err("Check mask dimensions and drawing limits before saving.".into());
        }
        Ok(bytes)
    }
}
