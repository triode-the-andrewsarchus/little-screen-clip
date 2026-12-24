use super::*;
use clip_optics::{field::jones::Jones, lightfield::Stack};
use std::io::Write;

enum Input<'a> {
    Rgba(&'a ImageArtwork),
    Photo(&'a Exposure),
    Stokes(&'a ResultImage),
    Angles(&'a Stack),
    Field(&'a Jones),
    Depth(&'a Attachment),
}

impl<'a> Input<'a> {
    fn asset(&self) -> Result<Asset<'a>, String> {
        Ok(match self {
            Self::Rgba(art) => Asset::Rgba(
                art.full.dimensions().into(),
                art.full.as_raw().as_slice().into(),
            ),
            Self::Photo(v) => Asset::Native {
                size: v.shot.size,
                linear: v.linear,
                pixels: v.shot.native.samples(),
            },
            Self::Stokes(plane) => Asset::Optical(plane.map.encode()?.into()),
            Self::Angles(stack) => Asset::Optical(stack.encode()?.into()),
            Self::Depth(depth) => {
                let mut bytes = Vec::with_capacity(8 + depth.field.encoded_len());
                for edge in depth.reference_size {
                    bytes.extend(edge.to_le_bytes());
                }
                bytes.extend(depth.field.encode());
                Asset::Optical(bytes.into())
            }
            Self::Field(field) => {
                let [s, p] = field.components();
                Asset::Optical(archive::encode_field(s, Some(p), "Imported wave")?.into())
            }
        })
    }

    fn info(&self) -> ([u32; 2], usize, String) {
        match self {
            Self::Rgba(a) => (a.full.dimensions().into(), 4, "RGBA".into()),
            Self::Photo(v) => (
                v.shot.size,
                v.shot.native.storage().stride(),
                v.shot.native.encoding().into(),
            ),
            Self::Stokes(plane) => (
                plane.map.size,
                archive::Samples::StokesRgb32.stride(),
                plane.map.source_name().into(),
            ),
            Self::Angles(stack) => {
                let count = stack.array().views();
                (
                    stack.size(),
                    stack.header().samples.stride() * count,
                    format!("{count} views"),
                )
            }
            Self::Depth(d) => (d.field.size(), 8, "Float depth and confidence".into()),
            Self::Field(v) => (
                [v.grid().side() as u32; 2],
                archive::Samples::Jones64.stride(),
                "Jones".into(),
            ),
        }
    }
}

impl Inputs {
    fn items(&self) -> Vec<(Role, Input<'_>)> {
        let mut items = Vec::new();
        if let Some(a) = &self.photo {
            items.push((Role::Photo, Input::Rgba(a)))
        }
        match &self.camera {
            Some(Active::Original(a)) => items.push((Role::Camera, Input::Photo(&a.exposure))),
            Some(Active::Map(a)) => {
                items.push((Role::Camera, Input::Stokes(a)));
                if let Some(stack) = &a.angular {
                    items.push((Role::Angles, Input::Angles(stack)))
                }
            }
            None => {}
        }
        if let Some(v) = &self.wave.original {
            items.push((Role::WavePhoto, Input::Photo(v)))
        }
        if let Some(v) = &self.wave.field {
            items.push((Role::Field, Input::Field(v)))
        }
        if let Some(v) = &self.wave.detector {
            items.push((Role::Detector, Input::Stokes(v)))
        }
        for (role, v) in [
            (Role::Mask, &self.wave.mask),
            (Role::Relief, &self.relief),
            (Role::Materials, &self.materials),
        ] {
            if let Some(art) = v {
                items.push((role, Input::Rgba(art)))
            }
        }
        if let Some(depth) = &self.depth {
            items.push((Role::PhotoDepth, Input::Depth(depth)));
        }
        items
    }

    pub(in super::super) fn inventory(&self) -> (Vec<String>, u64) {
        let mut bytes = 0;
        let labels = self
            .items()
            .iter()
            .map(|(role, item)| {
                let ([w, h], stride, kind) = item.info();
                bytes += u64::from(w) * u64::from(h) * stride as u64;
                format!("{} · {w} × {h} · {kind}", role.label())
            })
            .collect();
        (labels, bytes)
    }

    fn thumbnail(&self, p: &Project) -> Option<RgbaImage> {
        use bundle::PREVIEW_EDGE;
        let photo = || self.photo.as_ref().map(|v| &v.small);
        let camera = || match &self.camera {
            Some(Active::Original(v)) => Some(v.source().small),
            Some(Active::Map(v)) => Some(&v.small),
            None => photo(),
        };
        let native;
        let preview = if !p.wave.active {
            if !p.photo() {
                return None;
            }
            camera()?
        } else {
            match p.wave.binding() {
                Binding::SharedPhoto => photo()?,
                Binding::Stokes => self
                    .wave
                    .detector
                    .as_ref()
                    .map(|a| &a.small)
                    .or_else(camera)?,
                Binding::Original(linear) => {
                    let source = self.wave.original.as_ref()?.shot.light(linear);
                    native = Arc::new(super::super::super::data::display_rgb(
                        source,
                        egui::ecolor::gamma_u8_from_linear_f32,
                        &false.into(),
                    )?);
                    &native
                }
                _ => return None,
            }
        };
        let scale =
            (f64::from(PREVIEW_EDGE) / f64::from(preview.width().max(preview.height()))).min(1.);
        let extent = |n| (f64::from(n) * scale).round().max(1.) as u32;
        Some(image::imageops::thumbnail(
            &**preview,
            extent(preview.width()),
            extent(preview.height()),
        ))
    }
}

impl Snapshot {
    pub(in super::super) fn write(
        &self,
        out: &mut impl Write,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let mut assets = Vec::new();
        if self.inputs.inventory().1 > bundle::MAX_BYTES as u64 {
            return Err("The optical inputs exceed 1 GiB. Save large inputs separately.".into());
        }
        let json = serde_json::to_vec(&self.project).map_err(|e| e.to_string())?;
        Project::decode(&json)?;
        if let Some(thumb) = self.inputs.thumbnail(&self.project) {
            assets.push((
                Role::Preview,
                Asset::Rgba(thumb.dimensions().into(), thumb.into_raw().into()),
            ));
        }
        assets.push((Role::Layout, Asset::Layout(json.into())));
        for (role, input) in self.inputs.items() {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("Cancelled project export.".into());
            }
            assets.push((role, input.asset()?));
        }
        bundle::encode(out, &assets, cancel)
    }
}
