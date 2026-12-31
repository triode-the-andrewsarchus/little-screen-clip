//! Single-layer USD import in the disposable scene worker. The stage has
//! no filesystem resolver. Textures use the same admitted resources as the
//! specialist. Composition goes to the specialist as a whole, never a mix
//! of native and fallback primitives.
#![forbid(unsafe_code)]

mod geometry;
mod materials;
#[cfg(test)]
mod tests;

use crate::scene::{self, Header, Scene};
use openusd::{ar, sdf, usd, usdz, vt};
use openusd_schemas::geom::{self, ImageableExt};
use std::{fs::File, io, path::Path, process::ExitCode};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) fn convert(path: &Path) -> std::result::Result<ExitCode, String> {
    if !matches!(
        path.to_str(),
        Some(
            "/asset/__preview__.usd"
                | "/asset/__preview__.usda"
                | "/asset/__preview__.usdc"
                | "/asset/__preview__.usdz"
        )
    ) {
        return Err("Invalid USD asset path".into());
    }
    let bytes = scene::read(File::open(path).map_err(|e| e.to_string())?)?;
    let result = import(bytes, path.extension().is_some_and(|ext| ext == "usdz"));
    match result {
        Ok(Some(scene)) => {
            scene
                .write(io::stdout().lock())
                .map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        Ok(None) => Ok(ExitCode::from(3)),
        // A reader or schema compatibility gap may still work in OpenUSD.
        // Explicit limits, corrupt geometry and I/O errors remain failures.
        Err(e) if e.is::<openusd::Error>() || e.is::<openusd_schemas::SchemaError>() => {
            Ok(ExitCode::from(3))
        }
        Err(e) => Err(e.to_string()),
    }
}

// DefaultResolver may try arbitrary names from the scene. Even a layer
// referring to another member of the package must use the full importer.
struct Sealed;

impl ar::Resolver for Sealed {
    fn create_identifier(&self, path: &str, _: Option<&ar::ResolvedPath>) -> String {
        path.to_owned()
    }

    fn resolve(&self, _: &str) -> Option<ar::ResolvedPath> {
        None
    }

    fn resolve_for_new_asset(&self, _: &str) -> Option<ar::ResolvedPath> {
        None
    }

    fn open_asset(&self, _: &ar::ResolvedPath) -> io::Result<Box<dyn ar::Asset>> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

struct Source {
    layer: sdf::Layer,
    archive: Option<usdz::Archive>,
}

fn root_layer(bytes: Vec<u8>, packaged: bool) -> Result<Option<Source>> {
    let (layer, archive) = if packaged {
        let mut zip = usdz::Archive::from_bytes(bytes)?;
        let Some(name) = zip.root_entry()? else {
            return Ok(None);
        };
        if name.contains('/') || name.ends_with(".usdz") {
            return Ok(None);
        }
        let layer = zip.entry(&name)?;
        zip.verify(&name)?;
        (layer, Some(zip))
    } else {
        (bytes.into(), None)
    };
    if !layer.starts_with(b"#usda") && !layer.starts_with(b"PXR-USDC") {
        return Ok(None);
    }
    let Ok(layer) = sdf::Layer::from_bytes("preview", layer) else {
        return Ok(None);
    };
    if layer.data().has_field(&sdf::Path::abs_root(), "subLayers") || layer.has_relocates() {
        return Ok(None);
    }
    Ok(Some(Source { layer, archive }))
}

fn describe(stage: &usd::Stage, header: &mut Header, axis: geom::UpAxis, units: f64) -> Result<()> {
    header.detail("Up axis", axis.as_token());
    header.detail("Meters per unit", format!("{units:?}"));
    if let Some(name) = stage.default_prim() {
        let path = format!("/{}", name.as_str().trim_start_matches('/'));
        if stage.prim(path.as_str())?.is_valid()? {
            header.detail("Default prim", path);
        }
    }
    for (field, label) in [("documentation", "Description"), ("comment", "Comment")] {
        let value = match stage.stage_metadata(field)? {
            Some(vt::Value::String(s)) => s,
            _ => String::new(),
        };
        header.detail(label, value);
    }
    Ok(())
}

struct Reader {
    time: usd::TimeCode,
    axis: geom::UpAxis,
    units: f64,
    transforms: geom::XformCache,
    archive: Option<usdz::Archive>,
}

fn import(bytes: Vec<u8>, packaged: bool) -> Result<Option<Scene>> {
    let Some(Source { layer, archive }) = root_layer(bytes, packaged)? else {
        return Ok(None);
    };
    let stage = usd::Stage::builder()
        .resolver(Sealed)
        .schema_registry(openusd_schemas::schema_registry())
        .open_layer(layer)?;
    let axis = geom::stage_up_axis(&stage)?;
    let units = geom::stage_meters_per_unit(&stage)?;
    let time = usd::TimeCode::new(stage.start_time_code());
    let mut reader = Reader {
        time,
        axis,
        units,
        transforms: geom::XformCache::new(time),
        archive,
    };
    let mut scene = Scene::new("USD", &[])?;
    describe(&stage, &mut scene.header, axis, units)?;

    reader.read(&stage, scene)
}

impl Reader {
    fn read(&mut self, stage: &usd::Stage, mut scene: Scene) -> Result<Option<Scene>> {
        let prims = stage
            .prim("/")?
            .filtered_descendants(usd::PrimPredicate::DEFAULT_PROXIES)?;
        for (index, prim) in prims.enumerate() {
            let prim = prim?;
            let path = prim.path();
            if index >= 131_072 || path.prim_element_count() > 128 {
                return Err("USD hierarchy exceeds the preview budget".into());
            }
            if prim.has_composition_arc()? || !self.append(&prim, &mut scene)? {
                return Ok(None);
            }
        }
        if scene.faces.is_empty() || !stage.composition_errors().is_empty() {
            return Ok(None);
        }
        Ok(Some(scene))
    }

    /// False asks the reference importer to handle the entire stage.
    fn append(&mut self, prim: &usd::Prim, scene: &mut Scene) -> Result<bool> {
        let path = prim.path();
        let kind = prim.type_name()?.unwrap_or_default();
        let kind = kind.as_str();
        scene
            .header
            .detail(if kind.is_empty() { "Prim" } else { kind }, path);
        if !matches!(kind, "Mesh" | "Cube" | "Sphere" | "Cylinder" | "Cone") {
            return Ok(true);
        }
        let Some(image) = geom::Imageable::get(prim.stage(), path.clone())? else {
            return Ok(false);
        };
        if image.compute_visibility(self.time)? == geom::Visibility::Invisible {
            return Ok(true);
        }
        scene.begin_mesh()?;
        let Some(material) = materials::read(prim, scene, self.archive.as_mut())? else {
            return Ok(false);
        };
        let matrix = self.transforms.local_to_world_transform(prim)?;
        let start = scene.faces.len();
        let mut shape = geometry::Shape {
            scene,
            material,
            matrix,
            axis: self.axis,
            units: self.units,
            time: self.time,
        };
        shape.emit(prim, kind)?;
        scene.header.range(
            path.as_str().chars().take(128).collect(),
            start,
            scene.faces.len(),
        );
        Ok(true)
    }
}
