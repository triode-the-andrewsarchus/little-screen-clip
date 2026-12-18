//! Inspect a project without evaluating the layout or allocating its input
//! planes. A clipboard transfer additionally checks every optical sample.
use super::{Preview, Raster, Thumb};
use clip_optics::archive::bundle::{self, Asset, Entry, Role, Storage};
use std::{io::Read, sync::atomic::AtomicBool};

fn description(item: &Entry) -> String {
    let label = item.role.label();
    match item.storage {
        Storage::Layout { .. } => label.to_owned(),
        Storage::Optical { bytes } => format!("{label} ({:.2} MiB)", bytes as f64 / 1048576.),
        Storage::Rgba { size: [w, h] } => format!("{label} {w} × {h}"),
        Storage::Native {
            size: [w, h],
            encoding,
            linear,
        } => {
            let transfer =
                if linear || encoding == clip_optics::polarimetry::capture::Encoding::Rgb32F {
                    "linear"
                } else {
                    "sRGB"
                };
            format!("{label} {w} × {h} · {encoding:?} {transfer}")
        }
    }
}

pub(super) fn view(input: &mut impl Read, length: u64) -> Result<(String, Preview), String> {
    let entries = bundle::inspect(input, length)?;
    let summary = entries
        .iter()
        .filter(|v| v.role != Role::Preview)
        .map(description)
        .collect::<Vec<_>>()
        .join(" · ");
    let preview = if let Some(Entry {
        role: Role::Preview,
        storage: Storage::Rgba { size },
    }) = entries.first()
    {
        let [w, h] = size.map(|v| v as usize);
        let mut bytes = vec![0; w * h * 4];
        input.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        Preview::Input(Thumb {
            image: egui::ColorImage::from_rgba_unmultiplied([w, h], &bytes),
            texture: None,
        })
    } else {
        Preview::Description
    };
    Ok((summary, preview))
}

pub(super) fn validate_copy(mut bytes: &[u8], cancel: &AtomicBool) -> Result<(), String> {
    let n = bytes.len() as u64;
    bundle::decode(&mut bytes, n, cancel, |_, asset| {
        if let Asset::Optical(raw) = asset {
            Raster::validate_copy(&raw, cancel)?;
        }
        Ok(())
    })
}
