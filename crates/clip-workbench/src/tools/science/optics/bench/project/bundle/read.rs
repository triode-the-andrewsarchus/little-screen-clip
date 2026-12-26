use super::super::super::capture::Native;
use super::*;
use little_clip_core::file_source::ReadCheck;
use std::{io::Read, path::Path};

impl Inputs {
    fn image(
        &mut self,
        ctx: &Context,
        role: Role,
        [w, h]: [u32; 2],
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        let target = match role {
            Role::Photo => &mut self.photo,
            Role::Mask => &mut self.wave.mask,
            Role::Relief => &mut self.relief,
            Role::Materials => &mut self.materials,
            Role::Preview => return Ok(()),
            _ => return Err("Unexpected image binding.".into()),
        };
        let pixels = RgbaImage::from_raw(w, h, bytes).ok_or("Invalid embedded image size.")?;
        *target = Some(ImageArtwork::new(ctx, pixels));
        Ok(())
    }

    fn native(
        &mut self,
        ctx: &Context,
        role: Role,
        native: Native,
        linear: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let shot = Shot::from_project(ctx, native, cancel)?;
        if role == Role::Camera {
            let mut original = Original::prepare(ctx, shot);
            original.exposure.linear = linear || original.exposure.shot.is_float();
            self.camera = Some(Active::Original(original));
        } else {
            self.wave.original = Some(Exposure { shot, linear });
        }
        Ok(())
    }

    fn optical(
        &mut self,
        ctx: &Context,
        role: Role,
        bytes: &[u8],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        match role {
            Role::Camera | Role::Detector => {
                let result = ResultImage::from_map(ctx, Map::decode(bytes)?, None);
                if role == Role::Camera {
                    self.camera = Some(Active::Map(result));
                } else {
                    self.wave.detector = Some(result);
                }
            }
            Role::Angles => {
                let Some(Active::Map(result)) = &mut self.camera else {
                    return Err("The light field is missing its source map.".into());
                };
                let stack = clip_optics::lightfield::Stack::decode(bytes, cancel)?;
                if stack.size() != result.map.size || Some(stack.pitch_mm()) != result.map.pitch_mm
                {
                    return Err(
                        "The light field has a different size or pitch from its source.".into(),
                    );
                }
                result.angular = Some(Arc::new(stack));
            }
            Role::PhotoDepth => {
                let size: [u8; 8] = bytes
                    .get(..8)
                    .ok_or("Missing depth reference size.")?
                    .try_into()
                    .unwrap();
                let [a, b, c, d, e, f, g, h] = size;
                self.depth = Some(Attachment {
                    reference_size: [
                        u32::from_le_bytes([a, b, c, d]),
                        u32::from_le_bytes([e, f, g, h]),
                    ],
                    field: Arc::new(clip_optics::depth::Map::decode(&bytes[8..])?),
                });
            }
            Role::Field => {
                let (_, field) = archive::decode_field(bytes)?;
                self.wave.field = Some(Arc::new(field));
            }
            _ => return Err("Unexpected optical plane in project.".into()),
        }
        Ok(())
    }
}

impl Snapshot {
    pub(in super::super) fn read(
        ctx: &Context,
        input: &mut impl Read,
        length: u64,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mut project = None;
        let mut inputs = Inputs::default();
        bundle::decode(input, length, cancel, |role, asset| match asset {
            Asset::Layout(raw) => Project::decode(&raw).map(|p| project = Some(p)),
            Asset::Rgba(size, raw) => inputs.image(ctx, role, size, raw.into_owned()),
            Asset::Native {
                size,
                linear,
                pixels,
            } => inputs.native(ctx, role, Native::unpack(size, pixels)?, linear, cancel),
            Asset::Optical(raw) => inputs.optical(ctx, role, &raw, cancel),
        })?;
        let project = project.ok_or("Missing optical layout.")?;
        inputs.check(&project, false)?;
        Ok(Self { project, inputs })
    }

    pub(in super::super) fn file(
        ctx: &Context,
        path: &Path,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (mut file, identity) = ReadCheck::default().open(path, None, cancel)?;
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        let result = Self::read(ctx, &mut file, length, cancel)?;
        identity.check_file(&file)?;
        identity.check()?;
        Ok(result)
    }
}
