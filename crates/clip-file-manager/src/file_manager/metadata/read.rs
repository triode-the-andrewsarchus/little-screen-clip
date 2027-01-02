//! Reuses each format's bounded header/package reader, never rendered previews.
mod av;
mod books;
mod captures;
mod data;
mod diagrams;
mod electronics;
mod games;
mod geometry;
mod graphics;
mod records;
mod routes;
mod science;
mod sound;
mod storage;
mod text;
use super::{
    Choices, Entry, Field, ResultSummary, Summary,
    sorting::{self, Category},
};
use little_clip_core::file_format::lowercase_extension;
use std::{
    fs::File,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn supported(entry: &Entry) -> bool {
    // The Applications group also contains loose package members such as
    // .INSTALL. The installer reader only accepts complete package formats.
    match sorting::family(entry) {
        Category::Application => {
            little_clip_core::file_format::inspection_extension(&entry.path).is_some()
        }
        family => !family.fields().is_empty() || super::identify::candidate(entry),
    }
}

#[cfg(test)]
pub(super) fn load(entry: &Entry, cancel: &AtomicBool) -> ResultSummary {
    with_choices(entry, &Choices::default(), cancel)
}

pub(super) fn with_choices(entry: &Entry, choices: &Choices, cancel: &AtomicBool) -> ResultSummary {
    use super::super::filesystem::check_revision;
    if cancel.load(Ordering::Relaxed) {
        return Err("Metadata read cancelled".into());
    }
    check_revision(&entry.path, entry.revision)?;
    let out = if entry.directory {
        package(entry, choices, cancel)?
    } else {
        regular(entry, choices, cancel)?
    };
    check_revision(&entry.path, entry.revision)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Metadata read cancelled".into());
    }
    // Exercise the reader-to-menu contract on every format fixture.
    #[cfg(test)]
    for field in out.fields() {
        let family = out.family.unwrap_or_else(|| sorting::family(entry));
        assert!(
            family.fields().contains(&field),
            "{family:?} cannot display {field:?}"
        );
    }
    Ok(out)
}

fn package(entry: &Entry, choices: &Choices, cancel: &AtomicBool) -> ResultSummary {
    if entry.minecraft_world.is_some() {
        return games::world(entry, cancel);
    }
    let (root, mut file) = entry.open_package()?;
    let source = crate::file_source::FileSource::capture_file(&file)?;
    let mut out = Summary::default();
    match sorting::family(entry) {
        Category::Layered => {
            let ext = if entry
                .path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pxd"))
            {
                "pxd-directory"
            } else {
                "pxm-directory"
            };
            graphics::layers(&mut file, ext, cancel, &mut out)?;
        }
        Category::Array => science::datasets(&file, "zarr", Some(&root), cancel, &mut out)?,
        Category::Medical => {
            science::volume(&mut file, "dcm", Some(&root), cancel, choices, &mut out)?
        }
        Category::Sensor => science::recording(&mut file, "ros2-directory", cancel, &mut out)?,
        _ => {}
    }
    source.check_file(&file)?;
    Ok(out)
}

fn regular(entry: &Entry, choices: &Choices, cancel: &AtomicBool) -> ResultSummary {
    let (mut file, source) =
        crate::file_source::ReadCheck::default().open(&entry.path, None, cancel)?;
    let initial = sorting::family(entry);
    let mut out = super::identify::probe(entry, &mut file, cancel)?.unwrap_or_default();
    let family = out.family.unwrap_or(initial);
    if out.fields().next().is_none() && !family.fields().is_empty() {
        use std::io::Seek;
        file.rewind().map_err(|e| e.to_string())?;
        // Losing an optional tag must not undo positive format identification.
        if let Err(error) = read_tags(family, entry, &mut file, choices, cancel, &mut out)
            && initial == family
        {
            return Err(error);
        }
    }
    out.family = (initial != family).then_some(family);
    source.check_file(&file)?;
    Ok(out)
}

fn snapshot(file: &mut File, limit: usize) -> Result<Vec<u8>, String> {
    crate::file_source::read_held_snapshot(file, limit)
        .map(|(bytes, _)| bytes)
        .map_err(|e| e.to_string())
}

fn prefix(file: &File, limit: usize) -> Result<Vec<u8>, String> {
    let size = file
        .metadata()
        .map_err(|e| e.to_string())?
        .len()
        .min(limit as u64) as usize;
    let mut bytes = vec![0; size];
    file.read_exact_at(&mut bytes, 0)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// The admitted, rewound source and the category after content probes.
/// All group readers share the same handle, path and cancellation scope.
struct Input<'a> {
    family: Category,
    entry: &'a Entry,
    file: &'a mut File,
    cancel: &'a AtomicBool,
    ext: &'a str,
    choices: &'a Choices,
}

impl Input<'_> {
    fn wants(&self, fields: &[Field]) -> bool {
        fields.iter().any(|&f| self.choices.enabled(self.family, f))
    }
}

fn read_tags(
    family: Category,
    entry: &Entry,
    file: &mut File,
    choices: &Choices,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let ext = lowercase_extension(&entry.path).unwrap_or_default();
    let input = Input {
        family,
        entry,
        file,
        cancel,
        ext: &ext,
        choices,
    };
    match family {
        Category::Text => text::read(input, out),
        Category::Diagram => diagrams::read(input, out),
        Category::AnalysisSession
        | Category::Oscilloscope
        | Category::PowerRecording
        | Category::RfSweep
        | Category::IqCapture
        | Category::CanCapture
        | Category::PacketCapture
        | Category::LogicCapture
        | Category::Flowgraph
        | Category::PulseSignals
        | Category::RadioProgramming
        | Category::TagCapture
        | Category::OneWire => captures::read(input, out),
        Category::Array
        | Category::Weather
        | Category::Astronomy
        | Category::Optical
        | Category::Medical
        | Category::Sensor => science::read(input, out),
        Category::Book
        | Category::Handwriting
        | Category::Web
        | Category::Bibliography
        | Category::Genealogy
        | Category::Mail
        | Category::Contact
        | Category::Calendar
        | Category::Base
        | Category::Canvas
        | Category::Workflow
        | Category::Document
        | Category::Presentation
        | Category::Spreadsheet
        | Category::Notebook => records::read(input, out),
        Category::Model | Category::Database | Category::Table => data::read(input, out),
        Category::Vm
        | Category::Disk
        | Category::VirtualDisk
        | Category::Archive
        | Category::Torrent => storage::read(input, out),
        Category::Application => storage::application(input, out),
        Category::Embroidery => graphics::embroidery(input, out),
        Category::Chess => games::chess(input, out),
        Category::World | Category::Level | Category::GameResource => games::read(input, out),
        Category::Image
        | Category::Layered
        | Category::PageLayout
        | Category::VectorDesign
        | Category::Sprite
        | Category::Brushes
        | Category::Font
        | Category::ColorProfile
        | Category::Palette
        | Category::Lut => graphics::read(input, out),
        Category::Audio
        | Category::Multisample
        | Category::Notation
        | Category::VcvRack
        | Category::Preset
        | Category::Daw
        | Category::AudioPatch
        | Category::Wavetable => sound::read(input, out),
        Category::Pcb
        | Category::Schematic
        | Category::Component
        | Category::EdaProject
        | Category::Artwork
        | Category::Circuit
        | Category::Chip => electronics::read(input, out),
        Category::Scene
        | Category::Cad
        | Category::Material
        | Category::Motion
        | Category::Fabrication
        | Category::Laser => geometry::read(input, out),
        Category::Video | Category::Subtitle => av::read(input, out),
        Category::Gps | Category::VectorMap | Category::RasterMap => routes::read(input, out),
        _ => Ok(()),
    }
}

fn list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names
        .filter(|s| !s.is_empty())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .take(80)
        .collect::<Vec<_>>()
        .join(", ")
}

fn vcv_patch(
    entry: &Entry,
    file: &mut File,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let bytes = snapshot(file, clip_file_formats::vcv::MAX_PATCH_BYTES as usize)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Metadata read cancelled".into());
    }
    let document = clip_file_formats::vcv::read_patch_bytes_for_path(&entry.path, &bytes)?;
    out.number(Field::Modules, document.modules.len());
    out.number(Field::Cables, document.cables.len());
    out.number(Field::Rows, document.row_count());
    Ok(())
}

fn nearby([lat, lon]: [f64; 2], field: Field, out: &mut Summary) {
    use little_clip_core::geography::{basemap::wrap_lon_delta, preview::Context};
    let Some(city) = Context::new([lon, lat, lon, lat]).city else {
        return;
    };
    let [y, x] = city.lat_lon;
    if (y - lat).hypot(wrap_lon_delta(x - lon) * lat.to_radians().cos()) > 0.25 {
        return;
    }
    if field == Field::City {
        out.text(field, format!("Near {}", city.name));
        let (region, country) = city.area.rsplit_once(", ").unwrap_or(("", city.area));
        if !region.is_empty() {
            out.text(Field::Region, format!("≈ {region}"))
        }
        if !country.is_empty() {
            out.text(Field::Country, format!("≈ {country}"))
        }
    } else {
        out.text(field, format!("Near {}, {}", city.name, city.area));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Field, Value};
    use super::*;
    fn entry(path: &std::path::Path) -> Entry {
        super::super::super::filesystem::read_directory(
            path.parent().unwrap(),
            &AtomicBool::new(false),
        )
        .unwrap()
        .entries
        .into_iter()
        .find(|entry| entry.path == path)
        .unwrap()
    }
    fn fixture_summary(name: &str) -> Summary {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures");
        copy_summary(&path, name)
    }
    #[test]
    fn minecraft_counts_preserve_block_states_and_bedrock_manifest_versions() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/voxel");
        for ext in ["schematic", "schem", "litematic"] {
            let row = copy_summary(&root, &format!("arch.{ext}"));
            assert_eq!(row.count(Field::BlockVolume), Some(385), "{ext} {row:?}");
            assert_eq!(row.count(Field::BlockPalette), Some(5), "{ext}");
            assert!(row.value(Field::Elements).is_none());
            assert!(row.value(Field::BlockEntities).is_some());
        }
        let world = copy_summary(&root, "arch.nbt");
        assert_eq!(world.cell(Field::Seed), "12345");
        assert_eq!(world.cell(Field::GameMode), "Creative");
        for ext in ["mcpack", "mcaddon", "mctemplate"] {
            let row = copy_summary(&root, &format!("arch.{ext}"));
            assert_eq!(row.cell(Field::MinEngine), "1.21.0");
            assert_eq!(row.cell(Field::PackVersion), "1.2.0");
            assert_eq!(
                row.cell(Field::PackId),
                "dfadc000-b75f-4318-9245-000000000004"
            );
        }
    }

    #[test]
    fn versions_use_numeric_runs_and_signed_seeds_never_round() {
        let mut first = Summary::default();
        let mut next = Summary::default();
        first.text(Field::Version, "1.9");
        next.text(Field::Version, "1.10");
        assert!(first.value(Field::Version) < next.value(Field::Version));
        for key in [Field::Episode, Field::SeriesIndex, Field::Issue] {
            first.text(key, "S01E2");
            next.text(key, "S01E10");
            assert!(first.value(key) < next.value(key));
        }
        first.integer(Field::Seed, i64::MIN);
        next.integer(Field::Seed, i64::MIN + 1);
        assert!(first.value(Field::Seed) < next.value(Field::Seed));
    }

    fn copy_summary(folder: &std::path::Path, name: &str) -> Summary {
        let path = folder.join(name);
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join(name);
        std::fs::copy(path, &copy).unwrap();
        load(&entry(&copy), &false.into()).unwrap()
    }

    #[test]
    fn embroidery_columns_measure_sewing_and_only_explicit_stops() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/embroidery");
        for name in ["Wildflower.pes", "Wildflower.dst", "Wildflower.jef"] {
            let pattern = copy_summary(&root, name);
            assert_eq!(pattern.count(Field::Stitches), Some(553));
            assert_eq!(pattern.count(Field::ThreadChanges), Some(2), "{name}");
            assert_eq!(
                pattern.count(Field::Stops),
                (!name.ends_with("dst")).then_some(0),
                "{name}"
            );
            assert!(pattern.cell(Field::PatternWidth).ends_with(" mm"));
            assert!(pattern.cell(Field::PatternHeight).ends_with(" mm"));
            assert!(pattern.cell(Field::ThreadLength).ends_with(" m"));
        }
    }

    #[test]
    fn program_files_keep_graymaps_midi_and_mpc_assignments_separate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.pgm");
        std::fs::write(&path, b"P5\n1 1\n255\n\0").unwrap();
        assert_eq!(sorting::family(&entry(&path)), Category::Image);
        std::fs::write(&path, [0xc0, 1, 0xc0, 2, 0xc3, 3]).unwrap();
        let midi = load(&entry(&path), &false.into()).unwrap();
        assert_eq!(midi.family, Some(Category::Preset));
        assert_eq!(midi.value(Field::Messages), Some(&Value::Number(3)));
        assert_eq!(midi.value(Field::Channels), Some(&Value::Number(2)));
        let mut bank = vec![0; 0x2a04];
        bank[..2].copy_from_slice(&0x2a04u16.to_le_bytes());
        bank[4..20].copy_from_slice(b"MPC1000 PGM 1.00");
        bank[24..28].copy_from_slice(b"Kick");
        std::fs::write(&path, bank).unwrap();
        let item = entry(&path);
        let mpc = load(&item, &false.into()).unwrap();
        assert_eq!(
            mpc.family.unwrap_or_else(|| sorting::family(&item)),
            Category::Multisample
        );
        assert_eq!(mpc.value(Field::Pads), Some(&Value::Number(1)));
    }

    #[test]
    fn printing_compares_slicer_annotations_and_keeps_distinct_units() {
        let job = record(
            "frame.gcode",
            ";MINX:-1\n;MAXX:14.5\n;MINZ:0.25\n;MAXZ:4\n;filament_colour = #224466;#123456\n; filament used [mm] = 500, 750\n; filament used [g] = 1, 2\n; total filament used [g] = 3.1\n; filament used [cm3] = 2.5\n; fill_density = 20%\n;temperature = 190,210\n;bed_temperature=55\nM98 invalid\n",
        );
        for (key, want) in [
            (Field::SpanX, "15.5 mm"),
            (Field::SpanZ, "3.75 mm"),
            (Field::FilamentLength, "1.25 m"),
            (Field::MassG, "3.1 g"),
            (Field::MaterialVolume, "2.5 cm³"),
            (Field::Infill, "20 %"),
            (Field::NozzleC, "210 °C"),
            (Field::BedC, "55 °C"),
        ] {
            assert_eq!(job.cell(key), want, "{key:?}")
        }
        assert_eq!(job.count(Field::Spools), Some(2));
        assert!(job.value(Field::SpanY).is_none());
        let built = packed(
            "test.3mf",
            &[
                (
                    "3D/3dmodel.model",
                    r#"<model><resources><object id="1"/></resources><build><item objectid="1"/><item objectid="1"/><item objectid="1" printable="false"/></build></model>"#,
                ),
                (
                    "Metadata/project_settings.config",
                    r##"{"printer_model":"Unit","layer_height":"0.1","filament_type":["PETG","PLA"],"filament_colour":["#112233","#445566"],"filament_diameter":["1.75","1.75"],"bed_temperature":52,"nozzle_temperature":["205","220"],"sparse_infill_density":"15%"}"##,
                ),
                (
                    "Metadata/slice_info.config",
                    r##"<config><plate><metadata key="prediction" value="532"/><metadata key="layer_count" value="100"/><filament type="PLA" used_g="2.3" color="#445566" used_m="1.5"/><filament type="PETG" used_g="1.4" color="#112233" used_m="0.5"/></plate></config>"##,
                ),
            ],
        );
        let large = packed(
            "large.3mf",
            &[
                ("3D/3dmodel.model", &" ".repeat((4 << 20) + 1)),
                (
                    "Metadata/project_settings.config",
                    r#"{"printer_model":"Unit"}"#,
                ),
            ],
        );
        assert_eq!(large.cell(Field::Printer), "Unit");
        assert_eq!(large.count(Field::BuildItems), None);
        assert_eq!(built.count(Field::BuildItems), Some(2));
        assert_eq!(built.count(Field::Spools), Some(2));
        assert_eq!(built.cell(Field::Printer), "Unit");
        assert_eq!(built.cell(Field::PrintTime), "0:08:52");
        assert_eq!(built.cell(Field::NozzleC), "220 °C");
        assert_eq!(built.cell(Field::MassG), "3.7 g");
        assert_eq!(built.cell(Field::FilamentColors), "#112233, #445566");
        assert_eq!(built.cell(Field::BedC), "52 °C");
        assert_eq!(built.count(Field::Layers), Some(100));
        assert_eq!(built.cell(Field::FilamentLength), "2 m");
        assert_eq!(built.cell(Field::MaterialVolume), "≈4.8106 cm³");
        assert_eq!(built.cell(Field::Infill), "15 %");
        for ext in ["ctb", "photon", "pws", "pwma"] {
            let resin = fixture_summary(&format!("reef.{ext}"));
            assert_eq!(resin.cell(Field::BottomExposure), "20 s");
            assert_eq!(resin.cell(Field::LiftSpeed), "120 mm/min");
            assert_eq!(resin.cell(Field::RetractSpeed), "240 mm/min");
            assert_eq!(resin.cell(Field::MaterialVolume), "1.1 cm³");
        }
    }

    #[test]
    fn ic_columns_use_the_layout_header_without_loading_adjacent_technology_files() {
        let layout = record(
            "chip.def",
            "VERSION 5.8 ;\nDESIGN adder ;\nCOMPONENTS 17 ;\nNETS 42 ;\nPINS 6 ;\nVIAS 2 ;\nEND DESIGN",
        );
        assert_eq!(layout.cell(Field::MediaFormat), "DEF");
        assert_eq!(layout.cell(Field::Title), "adder");
        assert_eq!(layout.cell(Field::Version), "5.8");
        assert_eq!(layout.count(Field::Components), Some(17));
        assert_eq!(layout.count(Field::Nets), Some(42));
        assert_eq!(layout.count(Field::Pins), Some(6));
        assert_eq!(layout.count(Field::Vias), Some(2));

        let library = record(
            "gates.lef",
            "VERSION 5.8 ;\nMACRO add\n LAYER metal1 ;\n LAYER metal2 ;\nEND add\n",
        );
        assert_eq!(library.count(Field::Cells), Some(1));
        assert_eq!(library.count(Field::Layers), Some(2));
        assert!(library.value(Field::Nets).is_none());
        let compressed = record("chip.oas", b"%SEMI-OASIS\r\n\x01\x031.0");
        assert_eq!(compressed.cell(Field::Version), "1.0");
        assert!(compressed.value(Field::Cells).is_none());
    }

    #[test]
    fn fabrication_inventory_shares_units_and_never_needs_toolpath_or_raster_data() {
        let job = record(
            "demo.gcode",
            ";TIME:112\n;LAYER_COUNT:14\n;Layer height: 0.10\nM98 P3\n; printer_model = MK4\n; filament_type = PETG\n",
        );
        assert_eq!(job.cell(Field::Printer), "MK4");
        assert_eq!(job.cell(Field::Filament), "PETG");
        let resin = fixture_summary("reef.ctb");
        for f in [Field::PrintTime, Field::Layers, Field::LayerHeight] {
            assert!(job.value(f).is_some());
            assert_eq!(job.value(f), resin.value(f));
        }
        assert_eq!(job.cell(Field::PrintTime), "0:01:52");
        let cuts = fixture_summary("tile.lbrn2");
        assert_eq!(cuts.value(Field::EnabledLayers), Some(&Value::Number(2)));
        assert_eq!(cuts.value(Field::Engraving), Some(&Value::Number(1)));
    }

    #[test]
    fn bvh_and_material_headers_need_no_motion_values_or_local_textures() {
        let bvh = record(
            "demo.bvh",
            "HIERARCHY ROOT A { OFFSET 0 0 0 CHANNELS 1 Zrotation End Site { OFFSET 1 0 0 } } MOTION Frames: 20 Frame Time: 0.05\n",
        );
        assert_eq!(bvh.value(Field::Joints), Some(&Value::Number(1)));
        assert_eq!(bvh.value(Field::Frames), Some(&Value::Number(20)));
        assert_eq!(bvh.value(Field::Duration), Some(&Value::Number(1000)));
        let mtl = record(
            "demo.mtl",
            "newmtl Gloss\nPr 0.35\nNs 20\nmap_Kd missing.png\nnewmtl Wood\nmap_Pr rough.png\n",
        );
        assert_eq!(mtl.value(Field::Materials), Some(&Value::Number(2)));
        assert_eq!(mtl.value(Field::Textures), Some(&Value::Number(2)));
        assert_eq!(mtl.cell(Field::Roughness), "0.35");
        assert_eq!(mtl.cell(Field::FirstMaterial), "Gloss");
    }

    #[test]
    fn material_inputs_follow_the_first_surface_without_opening_textures() {
        let mtl = record(
            "test.mtl",
            "newmtl Metal\nKd 1 0.4 0.2\nKe 0.7 0.9 1\nPm 0.8\nPc 0.4\nPcr 0.03\nTr 0.25\nNi 1.46\nbump -bm 0.7 missing.png\ndisp -mm 0 1.5 ../missing.png\nnewmtl Water\nPm 0\n",
        );
        assert_eq!(mtl.cell(Field::BaseColor), "1 0.4 0.2");
        assert_eq!(mtl.cell(Field::Metalness), "0.8");
        assert_eq!(mtl.cell(Field::Opacity), "0.75");
        assert_eq!(mtl.cell(Field::NormalMap), "Yes");
        assert_eq!(mtl.cell(Field::HeightGain), "1.5");
        assert_eq!(mtl.cell(Field::BumpScale), "0.7");
        assert_eq!(mtl.count(Field::Textures), Some(2));
        let gltf = record(
            "test.gltf",
            r#"{"asset":{"version":"2.0"},"materials":[{"name":"Glass","doubleSided":false,
        "pbrMetallicRoughness":{"baseColorFactor":[1,0,0,0.5],"metallicFactor":0.15},
        "extensions":{"KHR_materials_ior":{"ior":1.5},"KHR_materials_clearcoat":{"clearcoatFactor":0.25},"KHR_materials_transmission":{"transmissionFactor":0.45}}}]}"#,
        );
        assert_eq!(gltf.cell(Field::FirstMaterial), "Glass");
        assert_eq!(gltf.cell(Field::BaseColor), "1 0 0");
        assert_eq!(gltf.cell(Field::Clearcoat), "0.25");
        assert_eq!(gltf.cell(Field::Transmission), "0.45");
        assert_eq!(gltf.cell(Field::TwoSided), "No");
        assert!(gltf.value(Field::CoatRoughness).is_none());
        let usd = record(
            "test.usda",
            r#"#usda 1.0
def Shader "Clay" {
    color3f inputs:subsurface_radius = (0.8, 0.2, 0.1)
    float inputs:subsurface = 0.75
    token info:id = "ND_standard_surface_surfaceshader"
    color3f inputs:subsurface_color.connect = </Other.outputs:color>
}
def Shader "Paint" {
    float inputs:subsurface = 1
}
"#,
        );
        assert_eq!(usd.cell(Field::ScatterRadius), "0.8 0.2 0.1");
        assert_eq!(usd.cell(Field::Subsurface), "0.75");
        assert!(usd.value(Field::ScatterColor).is_none());
    }

    #[test]
    fn gltf_scene_uses_instances_but_counts_shared_geometry_once() {
        use base64::prelude::*;
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(3, 4)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let uri = format!(
            "data:image/png;base64,{}",
            BASE64_STANDARD.encode(png.into_inner())
        );
        let mut doc = serde_json::json!({"asset":{"version":"2.0"},
            "nodes":[{"mesh":0,"scale":[2,2,2],"children":[1]},{"mesh":0,"translation":[3,0,0]}],"scenes":[{"nodes":[0]}],
            "skins":[{"joints":[0,1]},{"joints":[1]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"COLOR_0":1,"TEXCOORD_0":2},"targets":[{"POSITION":0}]}]}],
            "accessors":[{"count":3,"min":[0,0,0],"max":[1,2,3]},{"count":3},{"count":3},{"count":2,"min":[0],"max":[1.75]}],
            "animations":[{"samplers":[{"input":3},{"input":3}]}],
            "textures":[{"source":0},{"source":0}],"images":[{"uri":uri}]});
        let row = record("mesh.gltf", &doc.to_string());
        assert_eq!(row.count(Field::Triangles), Some(1));
        assert_eq!(row.count(Field::Nodes), Some(2));
        assert_eq!(row.count(Field::Textures), Some(2));
        assert_eq!(row.count(Field::TextureRam), Some(48));
        assert_eq!(row.count(Field::Duration), Some(1750));
        assert_eq!(row.count(Field::Joints), Some(2));
        assert_eq!(row.count(Field::MorphTargets), Some(1));
        assert_eq!(row.count(Field::UvSets), Some(1));
        assert_eq!(row.cell(Field::BoxVolume), "192.0000");
        doc["nodes"][1]["children"] = serde_json::json!([0]);
        doc["images"][0]["uri"] = serde_json::json!("no-external.png");
        let damaged = record("mesh.gltf", &doc.to_string());
        assert!(damaged.value(Field::BoxVolume).is_none());
        assert!(damaged.value(Field::TextureRam).is_none());
        assert_eq!(damaged.count(Field::Nodes), Some(2));
        let obj = record(
            "part.obj",
            "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4   # cap\n",
        );
        assert_eq!(obj.count(Field::Triangles), Some(2));
        assert_eq!(obj.cell(Field::Topology), "Quads");
    }

    #[test]
    fn optional_mesh_checks_use_winding_and_shared_positions() {
        let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf -3 -2 -1\n";
        let row = requested("solid.obj", obj, Category::Scene, Field::ClosedEdges);
        assert_eq!(row.cell(Field::ClosedEdges), "Yes");
        assert_eq!(row.count(Field::OpenEdges), Some(0));
        assert_eq!(row.cell(Field::SolidVolume), "0.16667");
        assert_eq!(row.cell(Field::Longest), "1.0000");
        assert!(row.value(Field::SelfCrossing).is_none());
        let sheet=b"solid x\nfacet normal 0 0 -1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid x\n";
        let row = requested("sheet.stl", sheet, Category::Scene, Field::OpenEdges);
        assert_eq!(row.count(Field::OpenEdges), Some(3));
        assert_eq!(row.count(Field::Flipped), Some(1));
        assert_eq!(row.cell(Field::SurfaceArea), "0.50000");
        assert_eq!(row.cell(Field::CentroidX), "0.33333");
        assert!(row.value(Field::SolidVolume).is_none());
        let obj=b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0.1 0.1 -1\nv 0.1 0.1 1\nv 2 2 2\nf 1 2 3\nf 4 5 6\nf 1 1 1\n";
        let row = requested("cross.obj", obj, Category::Scene, Field::SelfCrossing);
        assert_eq!(row.count(Field::SelfCrossing), Some(2));
        assert_eq!(row.count(Field::Degenerate), Some(1));
    }

    #[test]
    fn packed_splat_headers_are_independent_of_the_worker() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-scene/tests/fixtures");
        for name in [
            "packed-v4.spz",
            "two-gaussians.sog",
            "packed.compressed.ply",
        ] {
            let row = copy_summary(&fixtures, name);
            assert_eq!(row.cell(Field::PackedSplat), "Yes", "{name} {row:?}");
            assert_eq!(row.count(Field::Points), Some(2));
            assert!(row.count(Field::ShDegree).is_some());
            assert!(row.value(Field::MeanRadius).is_none());
        }
    }
    #[test]
    #[ignore = "Requires clip-scene-worker, bubblewrap and unprivileged user namespaces"]
    fn isolated_splat_statistics_reuse_decoded_points() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-scene/tests/fixtures");
        for name in [
            "packed-v4.spz",
            "two-gaussians.sog",
            "packed.compressed.ply",
        ] {
            let row = requested(
                name,
                &std::fs::read(fixtures.join(name)).unwrap(),
                Category::Scene,
                Field::MeanRadius,
            );
            assert!(row.value(Field::MeanAlpha).is_some(), "{name} {row:?}");
            assert!(row.value(Field::MaxScale).is_some());
        }
    }

    #[test]
    fn survey_samples_align_across_las_and_laz() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/models");
        let mut prior = None;
        for name in ["survey.las", "survey.laz"] {
            let row = requested(
                name,
                &std::fs::read(fixtures.join(name)).unwrap(),
                Category::Scene,
                Field::SurveyCount,
            );
            assert_eq!(row.count(Field::SurveyCount), Some(1140));
            assert_eq!(row.cell(Field::SpanX), "11.1000");
            assert_eq!(row.cell(Field::LastShare), "100.00%");
            assert!(row.value(Field::GpsMinimum).is_none());
            let fields = [
                Field::GroundShare,
                Field::MeanIntensity,
                Field::MaxIntensity,
            ]
            .map(|k| row.cell(k).to_owned());
            assert!(fields.iter().all(|s| !s.is_empty()));
            if let Some(expected) = prior {
                assert_eq!(fields, expected);
            }
            prior = Some(fields);
        }
    }

    #[test]
    fn lidar_samples_decode_gps_and_return_bits_per_point_layout() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/models");
        let mut f = std::fs::read(fixtures.join("survey.las")).unwrap();
        f.truncate(227);
        f[107..111].copy_from_slice(&2u32.to_le_bytes());
        f[111..131].fill(0);
        f[111..115].copy_from_slice(&1u32.to_le_bytes());
        f[115..119].copy_from_slice(&1u32.to_le_bytes());
        for (format, bits, offset) in [(1, 3, 20), (6, 4, 22)] {
            let mut raw = f.clone();
            if format == 6 {
                raw[25] = 4;
                raw.resize(375, 0);
                raw[94..96].copy_from_slice(&375u16.to_le_bytes());
                raw[96..100].copy_from_slice(&375u32.to_le_bytes());
                raw[107..131].fill(0);
                raw[247..255].copy_from_slice(&2u64.to_le_bytes());
                raw[255..263].copy_from_slice(&1u64.to_le_bytes());
                raw[263..271].copy_from_slice(&1u64.to_le_bytes());
            }
            raw[104] = format;
            let size = offset + 8;
            raw[105..107].copy_from_slice(&(size as u16).to_le_bytes());
            for (r, t) in [(1, 15_f64), (2, 18.25)] {
                let mut data = vec![0; size];
                data[14] = r | (2 << bits);
                data[if format == 1 { 15 } else { 16 }] = if r == 1 { 5 } else { 6 };
                data[offset..].copy_from_slice(&t.to_le_bytes());
                raw.extend(data);
            }
            let row = requested("sample.las", &raw, Category::Scene, Field::GpsSpan);
            assert_eq!(row.cell(Field::GpsSpan), "3.250 s");
            assert_eq!(row.count(Field::FirstReturns), Some(1));
            for key in [
                Field::FirstShare,
                Field::LastShare,
                Field::TallPlants,
                Field::BuildingsShare,
            ] {
                assert_eq!(row.cell(key), "50.00%");
            }
        }
    }

    fn record(name: &str, content: &(impl AsRef<[u8]> + ?Sized)) -> Summary {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        load(&entry(&path), &false.into()).unwrap()
    }

    #[test]
    fn message_fields_use_parsed_mailboxes_and_decoded_attachment_sizes() {
        let data = concat!(
            "Received: from relay.example.org by example.net; Wed, 1 Jan 2025 13:00:00 +0000\r\n",
            "Date: Wed, 1 Jan 2025 12:00:00 +0000\r\n",
            "To: \"Last, First\" <one@example.org>, two@example.org\r\n",
            "Cc: three@example.org\r\nBcc: four@example.org\r\n",
            "In-Reply-To: <parent@example.org>\r\n",
            "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=files\r\n\r\n",
            "--files\r\nContent-Type: text/plain\r\n\r\nhello\r\n",
            "--files\r\nContent-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=\"note.TXT\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--files--\r\n"
        );
        let m = record("sample.eml", data);
        assert_eq!(m.count(Field::Recipients), Some(4));
        assert_eq!(m.count(Field::Cc), Some(1));
        assert_eq!(m.count(Field::Attachments), Some(1));
        assert_eq!(m.count(Field::AttachmentSize), Some(5));
        assert_eq!(m.cell(Field::AttachmentTypes), "txt");
        assert_eq!(m.cell(Field::HasAttachments), "Yes");
        assert!(m.cell(Field::ReplyTo).contains("parent@example.org"));
        assert!(m.value(Field::Sent).is_some() && m.value(Field::Received) > m.value(Field::Sent));
        let boxfile = record(
            "messages.mbox",
            "From owner Sat Jan 1\nSubject: One\n\n>From the harbor\nFrom owner Sun Jan 2\nSubject: Two\n\nNext\n",
        );
        assert_eq!(boxfile.count(Field::Messages), Some(2));
        assert_eq!(boxfile.cell(Field::Subject), "One");
        let msg = fixture_summary("harbor.msg");
        assert_eq!(msg.count(Field::Attachments), Some(1));
        assert_eq!(msg.count(Field::AttachmentSize), Some(15));
        assert_eq!(msg.cell(Field::AttachmentTypes), "txt");
    }

    #[test]
    fn network_columns_distinguish_http_transactions_and_recorded_packets() {
        let har = record(
            "request.har",
            r#"{"log":{"entries":[{"startedDateTime":"2025-01-01T00:00:00Z","time":20,"request":{"method":"GET","url":"https://example.invalid/"},"response":{"status":404,"bodySize":42}}]}}"#,
        );
        assert_eq!(har.count(Field::Requests), Some(1));
        assert_eq!(har.count(Field::Packets), None);
        assert_eq!(har.count(Field::HttpErrors), Some(1));
        assert_eq!(har.count(Field::BodyBytes), Some(42));
        let mut bytes = vec![
            0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 1, 0, 0,
            0,
        ];
        for sec in [100u32, 102] {
            for word in [sec, 0, 14, 14] {
                bytes.extend(word.to_le_bytes());
            }
            bytes.extend([0; 14]);
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.pcap");
        std::fs::write(&path, bytes).unwrap();
        let p = load(&entry(&path), &false.into()).unwrap();
        assert_eq!(p.cell(Field::LinkType), "Ethernet");
        assert_eq!(p.count(Field::Packets), Some(2));
        assert_eq!(p.cell(Field::PacketRate), "1.0");
        assert!(p.value(Field::TrackStart) < p.value(Field::TrackEnd));
    }

    #[test]
    fn bus_inventory_deduplicates_ids_across_channels_and_requires_explicit_timing() {
        let bus = record(
            "frames.candump",
            "(1.000000) can0 078#FF000012\n(1.100000) can1 078#FF000012\n(1.200000) can1 079#AA\n",
        );
        assert_eq!(bus.count(Field::CanIds), Some(2));
        assert_eq!(bus.count(Field::Messages), Some(3));
        assert_eq!(bus.count(Field::Channels), Some(2));
        assert_eq!(bus.count(Field::Baud), None);
        let dbc = record(
            "console.dbc",
            "VERSION \"\"\n\nNS_ :\n\nBS_: 500\n\nBU_: Node\n\nBO_ 291 Console: 8 Node\n SG_ Code : 0|4@1+ (1,0) [0|15] \"\" Node\n\n",
        );
        assert_eq!(dbc.count(Field::CanIds), Some(1));
        assert_eq!(dbc.count(Field::Signals), Some(1));
        assert_eq!(dbc.count(Field::Baud), Some(500));
    }

    #[test]
    fn sigmf_columns_follow_both_pair_members() {
        use super::super::key;
        let dir = tempfile::tempdir().unwrap();
        let meta = dir.path().join("sample.sigmf-meta");
        let path = dir.path().join("sample.sigmf-data");
        std::fs::write(&path, [0; 512]).unwrap();
        let text = r#"{"global":{"core:version":"1.0.0","core:datatype":"ci8","core:sample_rate":8000},"captures":[{"core:sample_start":0,"core:frequency":900000}],"annotations":[{"core:sample_start":0,"core:sample_count":4,"core:label":"Test"}]}"#;
        std::fs::write(&meta, text).unwrap();
        let first = entry(&path);
        let token = false.into();
        let out = load(&first, &token).unwrap();
        assert_eq!(out.count(Field::Samples), Some(256));
        assert_eq!(out.count(Field::Annotations), Some(1));
        assert!(!out.cell(Field::Frequency).is_empty());
        assert!(!out.cell(Field::Duration).is_empty());
        std::fs::write(&meta, text.replace("8000", "16000")).unwrap();
        let second = entry(&path);
        assert_ne!(key(&first), key(&second));
        assert!(load(&first, &token).is_err());
        let current = load(&second, &token).unwrap();
        assert_ne!(out.cell(Field::Duration), current.cell(Field::Duration));
        assert_eq!(
            current.cell(Field::Duration),
            load(&entry(&meta), &token).unwrap().cell(Field::Duration)
        );
    }

    #[test]
    fn tone_power_uses_complex_samples_and_does_not_guess_a_clock() {
        let mut bytes = Vec::new();
        for i in 0..1024 {
            let t = std::f32::consts::TAU * i as f32 / 1024.;
            for v in [
                (100. * t).cos() + 0.1 * (60. * t).cos(),
                (100. * t).sin() + 0.1 * (60. * t).sin(),
            ] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let r = requested("tone.cf32", &bytes, Category::IqCapture, Field::Snr);
        assert_eq!(r.count(Field::Samples), Some(1024));
        assert_eq!(r.cell(Field::Snr), "≈20.0 dB");
        assert_eq!(r.value(Field::Rate), None);
        assert_eq!(r.value(Field::Frequency), None);
        let empty = requested("blank.cs8", &[0; 2048], Category::IqCapture, Field::Snr);
        assert_eq!(empty.value(Field::Snr), None);
    }

    #[test]
    fn read_sweep_and_pulse_bank_headers_and_omit_sampled_totals() {
        let sweep = record("amp.s1p", "# MHz S RI R 50\n2 0.1 0\n4 0.2 0\n");
        assert_eq!(sweep.count(Field::Points), Some(2));
        assert_eq!(sweep.count(Field::Ports), Some(1));
        assert_eq!(
            sweep.cell(Field::Bandwidth),
            little_clip_core::engineering::waveforms::display_value(2e6, "Hz")
        );
        let raw = "Filetype: Flipper SubGhz RAW File\nVersion: 1\nFrequency: 433920000\nProtocol: RAW\nRAW_Data: 40 -50\n";
        let sample = record("rf.sub", raw);
        assert_eq!(sample.cell(Field::Protocol), "RAW");
        assert_eq!(sample.count(Field::Pulses), Some(2));
        let cut = record(
            "rf.sub",
            &format!("{}{}", raw, "RAW_Data: 40 -50\n".repeat(4000)),
        );
        assert_eq!(cut.count(Field::Signals), None);
        assert!(!cut.cell(Field::MediaFormat).is_empty());
    }

    #[test]
    fn cad_indexes_headers_assemblies_and_building_records_without_rendering() {
        let body = "ISO-10303-21;\nHEADER;FILE_NAME('a','2024-12-28',('Kim'),(),'tool','Designer','');FILE_SCHEMA(('AP214'));ENDSEC;DATA;
        #7=NEXT_ASSEMBLY_USAGE_OCCURRENCE('#8','part','',#10,#11,$);
        #9=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#11,#12,$);
        #10=PRODUCT_DEFINITION('','','','');
        #11=PRODUCT_DEFINITION('','','','');
        #12=PRODUCT_DEFINITION('','','','');
        #14=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));
        #15=DATUM('A',#3);#16=MANIFOLD_SOLID_BREP('b',#4);
        #17=DESCRIPTIVE_REPRESENTATION_ITEM('Material','Steel');
        ENDSEC;END-ISO-10303-21;";
        let step = packed("test.stpz", &[("part.stp", body)]);
        assert_eq!(step.count(Field::Components), Some(2));
        assert_eq!(step.count(Field::StructDepth), Some(2));
        assert_eq!(step.count(Field::Solids), Some(1));
        assert_eq!(step.count(Field::Datums), Some(1));
        assert_eq!(step.cell(Field::FirstMaterial), "Steel");
        assert_eq!(step.cell(Field::CadSystem), "Designer");
        assert_eq!(step.cell(Field::Units), "mm");
        let truncated = record("bad.p21", body.split("#17").next().unwrap());
        assert_eq!(truncated.cell(Field::CadSchema), "AP214");
        assert_eq!(truncated.count(Field::Solids), None);
        let ifc = include_str!("../../../../little-clip-core/tests/fixtures/models/tower.ifc")
            .replace(
                ".ELEMENT.,$,$,$,$,$",
                ".ELEMENT.,(37,30,0),(-122,-15,0),$,$,$",
            )
            .replace("Lookout", "Lookout, A''s");
        for b in [
            record("tower.ifc", &ifc),
            packed("tower.ifczip", &[("building.ifc", &ifc)]),
        ] {
            assert_eq!(b.cell(Field::Project), "Lookout, A's");
            assert_eq!(b.count(Field::Storeys), Some(2));
            assert_eq!(b.cell(Field::Latitude), "37.50000°");
            assert_eq!(b.cell(Field::Longitude), "-122.25000°");
            assert_eq!(b.cell(Field::Units), "m");
            assert_eq!(b.cell(Field::CadSchema), "IFC2X3");
            assert_eq!(b.count(Field::Walls), Some(1));
        }
    }

    #[test]
    fn saved_cad_fields_do_not_require_a_thumbnail_or_executable_geometry() {
        let xml = r#"<Document ProgramVersion="1.1"><Objects><Object name="Box" type="Part::Box"/></Objects>
        <ObjectData><Object name="Box"><Properties>
        <Property name="Material"><Map><Item key="Name" value="Steel"/><Item key="Density" value="7.9e-06 kg/mm^3"/></Map></Property>
        <Property name="Length"><Float value="20"/></Property>
        <Property name="Width"><Float value="10"/></Property>
        <Property name="Height"><Float value="5"/></Property>
        <Property name="Ra"><String value="800 nm"/></Property>
        </Properties></Object></ObjectData></Document>"#;
        let info = packed("block.FCStd", &[("Document.xml", xml)]);
        assert_eq!(info.cell(Field::MaterialDensity), "7.9");
        assert_eq!(info.cell(Field::MassG), "7.9");
        assert_eq!(info.cell(Field::FinishRa), "0.8");
        assert_eq!(info.cell(Field::FirstMaterial), "Steel");
        assert_eq!(info.count(Field::Shapes), Some(1));
        let change=xml.replace("</Objects>",r#"<Object name="Hole" type="PartDesign::Hole"/></Objects>"#)
            .replace("</ObjectData>",r#"<Object name="Hole"><Properties><Property name="Threaded"><Bool value="true"/></Property></Properties></Object></ObjectData>"#);
        let part = packed("part.FCStd", &[("Document.xml", &change)]);
        assert_eq!(part.count(Field::Threaded), Some(1));
        assert_eq!(part.value(Field::MassG), None);
        let package = packed(
            "diagram.dwfx",
            &[(
                "manifest.xml",
                r#"<Manifest><Properties><Property name="SourceProductName" value="CAD"/></Properties><Sections><Section type="com.autodesk.dwf.ePlot"/><Section type="com.autodesk.dwf.eModel"/></Sections></Manifest>"#,
            )],
        );
        assert_eq!(package.count(Field::Sheets), Some(1));
        assert_eq!(package.count(Field::Models), Some(1));
        assert_eq!(package.cell(Field::CadSystem), "CAD");
    }

    #[test]
    #[ignore = "requires Open CASCADE DRAW and unprivileged user namespaces"]
    fn isolated_cad_properties_use_the_solid_not_the_triangle_preview() {
        let bytes =
            include_bytes!("../../../../little-clip-core/tests/fixtures/models/box-cad.zip");
        let mut zip = little_clip_core::zip_content::archive(bytes).unwrap();
        let step = little_clip_core::zip_content::entry(&mut zip, "box.step", 32 << 10).unwrap();
        for (name, bytes) in [
            ("box.step", step.as_slice()),
            ("box.stpz", bytes.as_slice()),
        ] {
            let row = requested(name, bytes, Category::Cad, Field::SolidVolume);
            assert_eq!(
                row.cell(Field::SolidVolume),
                "1500.0000 mm³",
                "{name} {row:?}"
            );
            assert_eq!(row.cell(Field::SurfaceArea), "1070.0000 mm²");
            assert_eq!(row.cell(Field::CentroidX), "12.5000 mm");
            assert_eq!(row.cell(Field::CentroidZ), "2.0000 mm");
            assert_eq!(row.cell(Field::ExtentY), "15.0000 mm");
            assert!(row.cell(Field::Inertia1).starts_with("1.0625e5"));
            assert!(row.value(Field::MassG).is_none());
        }
        let iges = little_clip_core::zip_content::entry(&mut zip, "box.igs", 64 << 10).unwrap();
        let row = requested("box.igs", &iges, Category::Cad, Field::SurfaceArea);
        assert_eq!(row.cell(Field::SurfaceArea), "1070.0000 mm²", "{row:?}");
    }

    #[test]
    fn cad_uses_saved_paper_layouts_and_top_level_script_controls() {
        let dxf = record(
            "plate.dxf",
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nLAYER\n2\nUnused\n0\nLAYOUT\n1\nModel\n0\nLAYOUT\n1\nSheet1\n0\nCIRCLE\n8\nDrill\n0\nEOF\n",
        );
        assert_eq!(dxf.cell(Field::Units), "mm");
        assert_eq!(dxf.count(Field::Sheets), Some(1));
        assert_eq!(dxf.count(Field::Layers), Some(2));
        let scad = record(
            "plate.scad",
            "width=3;\ninclude <unread.scad>\nmodule section(){n=1;}\ncube(width);",
        );
        assert_eq!(scad.count(Field::Parameters), Some(1));
    }

    #[test]
    fn sampler_controls_keep_routes_filters_and_recordings_distinct() {
        let source = r#"<DecentSampler name="Keys"><groups><group><sample path="never-open.wav"/><sample path="never-open.wav"/><oscillator waveform="sine" polyphony="8"/><oscillator waveform="saw"/></group></groups>
        <effects><effect type="lowpass" resonance="0.7" frequency="1800"/><effect type="delay"/></effects>
        <ui><binding/></ui><modulators><lfo><binding type="amp"/></lfo><envelope/></modulators><arpeggiator enabled="false"/></DecentSampler>"#;
        for name in ["example.dspreset", "mapping.xml"] {
            let summary = record(name, source);
            for (field, v) in [
                (Field::Regions, 2),
                (Field::Samples, 1),
                (Field::Lfos, 1),
                (Field::ModRoutes, 1),
                (Field::Polyphony, 8),
                (Field::Envelopes, 1),
                (Field::Effects, 2),
            ] {
                assert_eq!(
                    summary.count(field),
                    Some(v),
                    "{field:?} {name} {summary:?}"
                );
            }
            assert_eq!(summary.cell(Field::Arpeggiator), "Yes");
            assert_eq!(summary.cell(Field::Waveform), "saw, sine");
            assert_eq!(summary.cell(Field::Cutoff), "1800 Hz");
            assert_eq!(summary.cell(Field::Resonance), "0.7");
        }
        let preset = record(
            "lead.sfz",
            "<global> fil_type=lpf_2p cutoff=1200 resonance=4 <region> sample=*sine",
        );
        assert_eq!(preset.cell(Field::ResonanceDb), "4 dB");
        assert!(preset.value(Field::Resonance).is_none());
        assert_eq!(preset.count(Field::Samples), Some(0));
    }

    #[test]
    fn soundfont_has_distinct_samples_and_patch_headers() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/multisample/harbor.sf2");
        // Insert a sparse, padded chunk larger than the small-mapping limit.
        let bank = std::fs::read(fixture).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.sf2");
        let file = File::create(&path).unwrap();
        let padding = 8u32 << 20;
        file.write_all_at(b"RIFF", 0).unwrap();
        file.write_all_at(&(bank.len() as u32 + padding).to_le_bytes(), 4)
            .unwrap();
        file.write_all_at(b"sfbkJUNK", 8).unwrap();
        file.write_all_at(&padding.to_le_bytes(), 16).unwrap();
        file.write_all_at(&bank[12..], 20 + u64::from(padding))
            .unwrap();
        drop(file);
        let summary = load(&entry(&path), &false.into()).unwrap();
        assert_eq!(summary.count(Field::Patches), Some(2));
        assert_eq!(summary.cell(Field::Instrument), "Harbor Keys");
        assert!(summary.count(Field::Samples).is_some_and(|n| n > 0));
        assert!(summary.count(Field::MidiProgram).is_some());
    }

    #[test]
    fn notation_uses_score_totals_and_tuning_intervals() {
        let score = record(
            "t.musicxml",
            r#"<score-partwise><part><measure><note><pitch><step>C</step><octave>4</octave></pitch></note></measure></part></score-partwise>"#,
        );
        assert_eq!(score.count(Field::NoteCount), Some(1));
        assert_eq!(score.cell(Field::PitchRange), "C4–C4");
        let scale = record("t.scl", "Scale\n2\n4/3\n2/1\n");
        assert_eq!(scale.count(Field::Degrees), Some(2));
        assert_eq!(scale.cell(Field::ScaleSpan), "1200.00 cents");
        let abc = record("test.abc", "X:1\nT:Study\nM:4/4\nK:C\nCz|\n");
        assert_eq!(abc.cell(Field::Title), "Study");
        assert_eq!(abc.count(Field::NoteCount), Some(1));
    }

    #[test]
    fn web_fields_use_local_titles_and_hosts_without_url_parameters() {
        let page = record(
            "test.xhtml",
            r#"<html lang="fr"><head><title>A &amp; B</title><link rel="canonical" href="https://example.org/a?token=test"></head><body><h1>Other</h1><a href="file:///no">Example</a></body></html>"#,
        );
        assert_eq!(page.cell(Field::Website), "example.org");
        assert_eq!(page.cell(Field::Title), "A & B");
        assert_eq!(page.cell(Field::Language), "fr");
        assert_eq!(page.value(Field::Links), Some(&Value::Number(1)));
        let url = record(
            "demo.url",
            "[InternetShortcut]\nURL=https://example.org:8443/somewhere?token=test\n",
        );
        assert_eq!(url.cell(Field::Website), "example.org");
        assert_eq!(url.cell(Field::Scheme), "https");
        assert!(url.value(Field::Links).is_none());
        for name in ["demo.gdoc", "demo.gslides", "demo.gsheet"] {
            let shortcut = record(
                name,
                r#"{"url":"https://example.org/one?secret=false","doc_id":"demo"}"#,
            );
            assert_eq!(shortcut.cell(Field::Website), "example.org");
            assert_eq!(shortcut.fields().count(), 1);
        }
        let archive = record(
            "demo.mht",
            "Subject: Saved\r\nContent-Type: text/html\r\nContent-Location: https://local.example/link\r\n\r\n<body>Hello</body>",
        );
        assert_eq!(archive.cell(Field::Title), "Saved");
        assert_eq!(archive.cell(Field::Website), "local.example");
        let local = record(
            "demo.htm",
            r#"<link rel="canonical" href="https://user:pass@example.org"><h1>Local page</h1>"#,
        );
        assert_eq!(local.cell(Field::Title), "Local page");
        assert!(local.value(Field::Website).is_none());
    }

    #[test]
    fn collection_columns_count_records_not_directives_or_references() {
        let bib = record(
            "papers.bib",
            "@comment{skip}\n@book{one,year={2020}}\n@book{two,date={1999-09-06},doi={10.0/b}}",
        );
        assert_eq!(bib.cell(Field::Earliest), "1999");
        assert_eq!(bib.cell(Field::Latest), "2020");
        assert_eq!(bib.cell(Field::References), "2");
        assert_eq!(bib.cell(Field::WithDoi), "1");
        let ged = record(
            "tree.ged",
            "0 HEAD\n0 @I1@ INDI\n1 FAMS @F1@\n0 @F1@ FAM\n1 HUSB @I1@\n0 TRLR",
        );
        assert_eq!(ged.cell(Field::People), "1");
        assert_eq!(ged.cell(Field::Families), "1");
    }

    #[test]
    fn pcb_measurements_respect_cutouts_placement_exclusions_and_arc_traces() {
        let text = r#"(kicad_pcb (version 20240108)
            (setup (stackup (copper_finish "ENIG")))
            (gr_line (start 0 0) (end 20 0) (layer "Edge.Cuts"))
            (gr_line (start 0 10) (end 20 10) (layer "Edge.Cuts"))
            (gr_line (start 0 0) (end 0 10) (layer "Edge.Cuts"))
            (gr_line (start 20 0) (end 20 10) (layer "Edge.Cuts"))
            (gr_rect (start 5 5) (end 9 7) (layer "Edge.Cuts"))
            (footprint "R" (property "Reference" "R1") (property "Value" "1k") (attr smd))
            (footprint "R" (property "Reference" "R2") (property "Value" "1k") (attr smd))
            (footprint "F" (attr through_hole exclude_from_bom))
            (via blind (layers "F.Cu" "In2.Cu"))
            (via (layers "In1.Cu" "In2.Cu"))
            (via (layers "F.Cu" "B.Cu"))
            (segment (start 0 0) (end 3 4) (width 0.2) (layer "F.Cu"))
            (arc (start 2 1)(mid 3 2)(end 4 1)(width 0.075)(layer "B.Cu")))"#;
        let pcb = record("card.kicad_pcb", text);
        for (key, n) in [
            (Field::BlindVias, 1),
            (Field::BuriedVias, 1),
            (Field::BomLines, 1),
            (Field::Smd, 2),
            (Field::ThroughHole, 1),
        ] {
            assert_eq!(pcb.count(key), Some(n), "{key:?} {pcb:?}");
        }
        assert_eq!(pcb.cell(Field::TraceLength), "8.14 mm");
        assert_eq!(pcb.cell(Field::Narrowest), "0.0750 mm");
        assert_eq!(pcb.cell(Field::BoardArea), "1.9200 cm²");
        assert_eq!(pcb.cell(Field::Finish), "ENIG");
        let via = record(
            "open.kicad_pcb",
            &text.replacen("(end 20 0)", "(end 21 0)", 1),
        );
        assert!(via.value(Field::BoardArea).is_none());
        let project = record(
            "card.kicad_pro",
            r#"{"meta":{"version":1},"board":{"design_settings":{"rules":{"min_track_width":0.05,"min_clearance":0.15}}}}"#,
        );
        assert_eq!(project.cell(Field::TraceRule), "0.0500 mm");
        assert_eq!(project.cell(Field::Clearance), "0.1500 mm");
        let job = record(
            "card.gbrjob",
            r#"{"GeneralSpecs":{"Finish":"HASL","LayerNumber":4},"DesignRules":[{"MinLineWidth":0.12,"LineToLine":0.2}]}"#,
        );
        assert_eq!(job.cell(Field::Finish), "HASL");
        assert_eq!(job.cell(Field::TraceRule), "0.1200 mm");
        let schema = record(
            "power.kicad_sch",
            r#"(kicad_sch (version 20230121)(symbol (lib_id "power:GND"))(symbol (lib_id "Device:R")))"#,
        );
        assert_eq!(schema.count(Field::Symbols), Some(2));
        assert_eq!(schema.count(Field::Components), Some(1));
    }

    #[test]
    fn electronics_columns_sort_saved_counts_and_real_board_units() {
        let pcb = record(
            "demo.kicad_pcb",
            r#"(kicad_pcb (version 20221018)
         (general (thickness 1.6)) (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
         (net 0 "") (net 1 "PWR") (footprint "test" (pad 1 smd)) (via)
         (gr_line (start 0 0) (end 4 9) (layer "Edge.Cuts"))
         (gr_line (start 0 0) (end 400 90) (layer "F.SilkS")))"#,
        );
        assert_eq!(pcb.value(Field::Copper), Some(&Value::Number(2)));
        assert_eq!(pcb.value(Field::Components), Some(&Value::Number(1)));
        assert_eq!(pcb.cell(Field::BoardWidth), "4.00 mm");
        assert_eq!(pcb.cell(Field::Thickness), "1.60 mm");
        let sch = record(
            "amp.asc",
            "Version 4\nSHEET 1 880 680\nWIRE 0 0 0 10\nSYMBOL res 16 32 R0\n",
        );
        assert_eq!(sch.value(Field::Wires), Some(&Value::Number(1)));
        assert_eq!(sch.value(Field::Components), Some(&Value::Number(1)));
        assert!(sch.value(Field::Copper).is_none());
    }

    #[test]
    fn sorting_uses_headers_and_counts_without_evaluating_the_contents() {
        let mail = record(
            "letter.eml",
            "From: owner@example.org\r\nSubject: Ocean\r\nDate: Wed, 1 Jan 2025 12:04:03 +0000\r\n\r\nFrom: not-a-header",
        );
        assert!(mail.cell(Field::Sender).contains("owner@example.org"));
        assert_eq!(mail.cell(Field::Subject), "Ocean");
        assert!(mail.value(Field::Sent).is_some());
        let contact = record(
            "client.vcf",
            "BEGIN:VCARD\nVERSION:3.0\nFN:Alex Ray\nORG:Harbor\nPHOTO;ENCODING=b:bad!\nEND:VCARD\n",
        );
        assert_eq!(contact.cell(Field::ContactName), "Alex Ray");
        assert_eq!(contact.cell(Field::Organization), "Harbor");
        let events = record(
            "events.ics",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20261225T100000Z\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20200102T100000Z\nEND:VEVENT\nEND:VCALENDAR",
        );
        assert_eq!(events.value(Field::Events), Some(&Value::Number(2)));
        assert!(events.value(Field::FirstEvent) < events.value(Field::LastEvent));
        let data = record(
            "samples.csv",
            "name,description\none,\"line one\nline two\"\n",
        );
        assert_eq!(
            (data.cell(Field::Rows), data.cell(Field::Columns)),
            ("2", "2")
        );
        assert!(data.value(Field::Formulas).is_none());
        let note = record(
            "cells.ipynb",
            r#"{"nbformat":4,"cells":[{"cell_type":"code","source":"exit()"},{"cell_type":"markdown","source":"Hi"}]}"#,
        );
        assert_eq!(
            (note.cell(Field::Cells), note.cell(Field::CodeCells)),
            ("2", "1")
        );
    }

    #[test]
    fn complete_record_counts_do_not_decode_outputs_or_count_folded_lines() {
        let cards = record(
            "both.vcf",
            "\u{feff}BEGIN:VCARD\r\nFN:One\r\nNOTE:hi\r\n END:VCARD\r\nEND:VCARD\r\nbegin:vcard\nFN:Two\nend:vcard\n",
        );
        assert_eq!(cards.count(Field::Contacts), Some(2));
        assert_eq!(
            record("partial.vcf", "BEGIN:VCARD\nFN:One\n").count(Field::Contacts),
            None
        );
        let plan = record(
            "work.ics",
            "BEGIN:VCALENDAR\nBEGIN:VTODO\nSUMMARY:Work\nEND:VTODO\nEND:VCALENDAR",
        );
        assert_eq!(plan.count(Field::Tasks), Some(1));
        assert_eq!(plan.count(Field::Events), Some(0));
        let nb = record(
            "results.ipynb",
            r#"{"nbformat":4,"cells":[
            {"cell_type":"code","source":"exit()","execution_count":null},
            {"cell_type":"code","source":[],"execution_count":2,"outputs":[{"data":{"image/png":"bad","image/svg+xml":"bad"}}]},
            {"cell_type":"markdown","source":"Note"},{"cell_type":"raw","source":""}]}"#,
        );
        assert_eq!(nb.cell(Field::Execution), "Partial");
        for key in [
            Field::MarkdownCells,
            Field::RawCells,
            Field::Executed,
            Field::Figures,
        ] {
            assert_eq!(nb.count(key), Some(1));
        }
    }

    #[test]
    fn text_shape_and_log_clocks_are_numeric_and_do_not_count_trailing_breaks() {
        let row = record(
            "hello.py",
            "\u{feff}#!/usr/bin/python3\r\nif True:\n    print('猫')\r\r",
        );
        assert_eq!(row.cell(Field::Language), "Python");
        assert_eq!(row.cell(Field::HasShebang), "Yes");
        assert_eq!(row.cell(Field::Endings), "Mixed");
        assert_eq!(row.count(Field::Lines), Some(4));
        assert_eq!(row.count(Field::NonBlank), Some(3));
        assert_eq!(row.count(Field::IndentSize), Some(4));
        let row = record("tabs.txt", "a\t猫\n\n");
        assert_eq!(row.count(Field::MaxColumns), Some(10));
        assert_eq!(row.count(Field::Blank), Some(1));
        let log = record(
            "events.log",
            "2026-12-15T10:00:00Z [WARN] disk\n  backtrace\n2026-12-15T11:00:00+02:00 error: disconnect\n",
        );
        assert_eq!(log.count(Field::LogEntries), Some(2));
        assert_eq!(log.count(Field::Errors), Some(1));
        assert_eq!(log.count(Field::Warnings), Some(1));
        assert_eq!(log.cell(Field::FirstLog), "2026-12-15 09:00:00 UTC");
        let local = record(
            "work.log",
            "2026-12-15 09:05:02 INFO ok\n2026-12-15 08:00:00 ERROR oops",
        );
        assert_eq!(local.cell(Field::LastLog), "2026-12-15 09:05:02");
    }

    #[test]
    fn utf16_line_lengths_use_display_columns_and_reject_partial_code_units() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("wide.txt");
        let mut bytes: Vec<_> = "\u{feff}hi\r\n猫猫"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(&p, &bytes).unwrap();
        let row = load(&entry(&p), &false.into()).unwrap();
        assert_eq!(row.cell(Field::Bom), "Yes");
        assert_eq!(row.cell(Field::Encoding), "UTF-16LE");
        assert_eq!(row.count(Field::MaxColumns), Some(4));
        bytes.pop();
        std::fs::write(&p, &bytes).unwrap();
        assert_eq!(
            load(&entry(&p), &false.into()).unwrap().count(Field::Lines),
            None
        );
    }

    #[test]
    fn log_ranges_never_mix_clocks_or_use_a_partial_file_as_a_total() {
        let mixed = record(
            "clock.log",
            "2026-12-15T10:00:00Z [WARN] disk\n2026-12-15 08:00:00 ERROR oops\n",
        );
        assert_eq!(mixed.count(Field::LogEntries), Some(2));
        assert!(mixed.value(Field::FirstLog).is_none());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.log");
        let file = std::fs::File::create(&path).unwrap();
        file.write_all_at(b"INFO hi\n", 0).unwrap();
        file.set_len((4 << 20) + 1).unwrap();
        let row = load(&entry(&path), &false.into()).unwrap();
        assert_eq!(row.count(Field::Lines), None);
        assert_eq!(row.count(Field::LogEntries), None);
    }

    #[test]
    fn dicom_descriptive_fields_are_off_by_default_and_individually_requested() {
        let mut bytes =
            include_bytes!("../../../../clip-file-formats/tests/fixtures/phantom.dcm").to_vec();
        let at = bytes
            .windows(6)
            .position(|b| b == b"\x18\0\x50\0DS")
            .unwrap();
        bytes.splice(at..at,b"\x08\0\x70\0LO\x04\0Test\x10\0\x20\0LO\x04\0P001\x10\0\x40\0CS\x02\0F \x10\0\x10\x10AS\x04\x00003W\x18\0\x10\0LO\x04\0None".iter().copied());
        let r = requested("scan.dcm", &bytes, Category::Medical, Field::PatientId);
        assert_eq!(r.cell(Field::Modality), "OT");
        assert_eq!(r.cell(Field::Thickness), "1.5 mm");
        assert_eq!(r.cell(Field::ScannerMaker), "Test");
        assert_eq!(r.cell(Field::PatientId), "P001");
        for f in [Field::PatientAge, Field::PatientSex, Field::Contrast] {
            assert!(r.value(f).is_none());
        }
        let r = requested("scan.dcm", &bytes, Category::Medical, Field::PatientAge);
        assert_eq!(r.cell(Field::PatientAge), "3 wk");
        assert!(r.value(Field::PatientId).is_none());
        let r = requested("scan.dcm", &bytes, Category::Medical, Field::Contrast);
        assert_eq!(r.cell(Field::Contrast), "No");
    }

    fn requested(name: &str, bytes: &[u8], family: Category, field: Field) -> Summary {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let row = entry(&path);
        let token = AtomicBool::new(false);
        let mut choices = Choices::default();
        assert!(
            with_choices(&row, &choices, &token)
                .unwrap()
                .value(field)
                .is_none()
        );
        choices.edit(family, super::super::ColumnEdit::Show(field, true));
        with_choices(&row, &choices, &token).unwrap()
    }
    #[test]
    fn syntax_scans_skip_literals_and_block_comments() {
        let row = requested(
            "part.rs",
            br##"use std::fs;
/// true
pub struct Part;
#[test]
fn should_work() {
    let message = r#"fn fake() // TODO"#;
    /* fn hidden()
       HACK */
    if message.is_empty() { assert_eq!(1,2); } // FIXME
}
"##,
            Category::Text,
            Field::Functions,
        );
        for f in [
            Field::Functions,
            Field::Tests,
            Field::Assertions,
            Field::Imports,
            Field::TypeDecls,
            Field::Exports,
        ] {
            assert_eq!(row.count(f), Some(1), "{f:?} {row:?}");
        }
        assert_eq!(row.count(Field::CommentLines), Some(3));
        assert_eq!(row.count(Field::CodeMarkers), Some(2));
        assert_eq!(row.cell(Field::DocRatio), "50.0%");
        assert_eq!(row.count(Field::Complexity), Some(2));
        let py=requested("app.py",b"# def hidden():\nfrom x import y\ndef test_read():\n    \"\"\"example\"\"\"\n    if y and x:\n        assert True\n",Category::Text,Field::Functions);
        assert_eq!(py.cell(Field::DocRatio), "100.0%");
        assert_eq!(py.count(Field::Functions), Some(1));
        assert_eq!(py.count(Field::Tests), Some(1));
        assert_eq!(py.count(Field::Complexity), Some(3));
    }
    #[test]
    fn markup_uses_structural_counts_and_only_bundled_meta_schemas() {
        let md = record(
            "page.md",
            "+++\ntitle='Page'\n[params]\ntag='x'\n+++\n# Test\n",
        );
        assert_eq!(md.cell(Field::FrontMatter), "TOML");
        assert_eq!(md.count(Field::FrontKeys), Some(2));
        let y = record("config.yml", "- name: one\n- name: two\n");
        assert_eq!(y.cell(Field::StructRoot), "Array");
        assert_eq!(y.count(Field::StructKeys), Some(2));
        assert_eq!(y.count(Field::StructDepth), Some(3));
        let x = record(
            "data.xml",
            "<x:root xmlns:x='urn:example'><x:entry a='1'>value</x:entry><!--hi--></x:root>",
        );
        assert_eq!(x.cell(Field::StructRoot), "root");
        assert_eq!(x.cell(Field::SchemaUri), "urn:example");
        assert_eq!(x.count(Field::Nodes), Some(2));
        assert_eq!(x.count(Field::StructDepth), Some(2));
        for (uri, ty, status) in [
            (
                "https://json-schema.org/draft/2020-12/schema",
                "string",
                "Valid",
            ),
            (
                "http://json-schema.org/draft-07/schema#",
                "banana",
                "Invalid",
            ),
            ("file:///missing", "banana", "Unvalidated"),
            ("https://example.org/x", "string", "Unvalidated"),
        ] {
            let json = serde_json::json!({"$schema":uri,"items":{"type":ty}}).to_string();
            let doc = requested(
                "data.json",
                json.as_bytes(),
                Category::Text,
                Field::SchemaCheck,
            );
            assert_eq!(doc.count(Field::Nodes), Some(4));
            assert_eq!(doc.cell(Field::SchemaCheck), status);
        }
    }
    #[test]
    fn diagram_inventory_reuses_the_documented_sources_without_rendering() {
        let folder =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/diagrams");
        for (name, key, n) in [
            ("request.seqdiag", Field::Participants, 3),
            ("request.seqdiag", Field::Links, 4),
            ("pipeline.drawio", Field::Nodes, 2),
            ("pipeline.drawio", Field::Links, 1),
            ("schema.dbml", Field::Tables, 2),
            ("drawing.excalidraw", Field::Strokes, 1),
            ("bus-handshake.wavejson", Field::Signals, 6),
            ("harness.wireviz", Field::Connectors, 2),
            ("pipeline.d2", Field::Links, 3),
            ("pipeline.d2", Field::Nodes, 4),
        ] {
            let row = copy_summary(&folder, name);
            assert_eq!(row.count(key), Some(n), "{name}: {row:?}");
        }
        let flow = record(
            "build.mmd",
            "flowchart LR\nsubgraph Build\nA-->B\nend\nB-->C\n",
        );
        assert_eq!(flow.cell(Field::Renderer), "Mermaid");
        assert_eq!(flow.cell(Field::LayoutDirection), "LR");
        assert_eq!(flow.count(Field::Subgraphs), Some(1));
        assert_eq!(flow.count(Field::Links), Some(2));
        let seq = record(
            "request.mermaid",
            "sequenceDiagram\nUser->>App: Click\nApp->>User: Ready\n",
        );
        assert_eq!(seq.count(Field::Participants), Some(2));
        let dot = record(
            "jobs.gv",
            r#"digraph jobs {rankdir=LR; a [label="a -> b"]; a -> b; }"#,
        );
        assert_eq!(dot.count(Field::Links), Some(1));
        assert_eq!(dot.count(Field::Nodes), Some(2));
    }

    #[test]
    fn diagram_packages_use_actual_pages_and_skip_incomplete_totals() {
        let graph = r#"<mxGraphModel><root><mxCell vertex="1"/></root></mxGraphModel>"#;
        let page = clip_diagrams::diagram::drawio_source::encode_page(graph, 1 << 20).unwrap();
        let pair = format!("<mxfile><diagram>{graph}</diagram><diagram>{page}</diagram></mxfile>");
        let svg = format!(
            r#"<svg content="{}"/>"#,
            pair.replace("<mxfile>", r#"<mxfile name="%ff">"#)
                .replace('<', "&lt;")
                .replace('"', "&quot;")
        );
        let embedded = record("flow.drawio.svg", &svg);
        assert_eq!(embedded.count(Field::Nodes), Some(2));
        let compressed = record("flow.drawio", &pair);
        assert_eq!(compressed.count(Field::Pages), Some(2));
        assert_eq!(compressed.count(Field::Nodes), Some(2));
        let bad = record("flow.drawio", &pair.replace(&page, "not base64"));
        assert_eq!(bad.count(Field::Pages), Some(2));
        assert!(bad.count(Field::Nodes).is_none());
        let row = packed(
            "mind.xmind",
            &[(
                "content.json",
                r#"[{"title":"Notes","rootTopic":{"id":"a","title":"Ideas"}}]"#,
            )],
        );
        assert_eq!(row.count(Field::Pages), Some(1));
        assert_eq!(row.count(Field::Nodes), Some(1));
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/office");
        for name in ["process.vdx", "process.vsdx"] {
            let row = copy_summary(&fixtures, name);
            assert_eq!(row.count(Field::Pages), Some(2), "{name} {row:?}");
            assert!(
                row.count(Field::Nodes).is_some_and(|n| n >= 3),
                "{name} {row:?}"
            );
        }
    }

    #[test]
    fn csv_dialect_and_header_evidence_are_not_assumed_from_suffix() {
        let row = record("table.csv", "Shape|Pieces\n\"Round, small\"|7\nSquare|\n");
        assert_eq!(row.cell(Field::HeaderHint), "Yes");
        assert_eq!(row.cell(Field::Delimiter), "Pipe");
        assert_eq!(row.count(Field::FilledCells), Some(5));
        let numbers = record("plain.csv", "1,2\n3,4\n");
        assert_eq!(numbers.cell(Field::HeaderHint), "No");
        let words = record("maybe.csv", "a;b\nc;d\n");
        assert_eq!(words.cell(Field::Delimiter), "Semicolon");
        assert!(words.value(Field::HeaderHint).is_none());
    }

    #[test]
    fn scientific_fields_are_source_sizes_and_typed_keys() {
        let matrix = fixture_summary("tide.mat");
        assert_eq!(
            matrix.value(Field::Shape),
            Some(&Value::Dimensions(vec![3, 18, 32]))
        );
        assert_eq!(matrix.cell(Field::Elements), "1728");
        assert_eq!(
            matrix.count(Field::Variables),
            matrix.count(Field::Datasets)
        );
        // 1,728 singles, 50 int64 values and the six-character station name.
        assert_eq!(matrix.count(Field::Variables), Some(4));
        assert_eq!(
            matrix.count(Field::ArrayBytes),
            Some(1728 * 4 + 50 * 8 + 6 * 2)
        );
        for name in ["breeze.grib", "breeze.grib2"] {
            let forecast = fixture_summary(name);
            assert_eq!(forecast.cell(Field::Forecast), "2026-03-15 06:00:00 UTC");
            assert_eq!(
                forecast.value(Field::Level),
                Some(&Value::Signed(500_000_000))
            );
        }
        let scan = fixture_summary("phantom.nii.gz");
        assert_eq!(scan.cell(Field::Slices), "24");
        assert_eq!(scan.cell(Field::Frames), "2");
        assert_eq!(fixture_summary("ridge.tif").cell(Field::Bands), "4");
        assert_eq!(fixture_summary("rover.mcap").cell(Field::Messages), "42");
        assert_eq!(
            fixture_summary("rover.bag").value(Field::Duration),
            Some(&Value::Number(9750))
        );
    }

    #[test]
    fn xisf_properties_share_units_with_fits_without_reading_pixel_data() {
        let xml=br#"<xisf xmlns="http://www.pixinsight.com/xisf" version="1.0">
        <Image geometry="100:80:1" sampleFormat="UInt16" colorSpace="Gray" location="attachment:4096:16000">
        <Property id="Observation:Center:RA" type="Float64" value="187.5"/>
        <Property id="Instrument:Telescope:FocalLength" type="Float32" value="0.8"/>
        <Property id="Instrument:Telescope:Aperture" type="Float32" value="0.16"/>
        <Property id="Instrument:ExposureTime" type="Float32" value="30"/>
        <Property id="Instrument:Camera:Gain" type="Float32" value="1.2"/>
        </Image></xisf>"#;
        let mut bytes = b"XISF0100".to_vec();
        bytes.extend((xml.len() as u32).to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend(xml);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("observatory.xisf");
        std::fs::write(&path, bytes).unwrap();
        let image = load(&entry(&path), &false.into()).unwrap();
        assert_eq!(image.cell(Field::RightAscension), "187.500000°");
        assert_eq!(image.cell(Field::Resolution), "100 × 80");
        assert_eq!(image.count(Field::Pixels), Some(8000));
        assert_eq!(image.cell(Field::Orientation), "Landscape");
        assert_eq!(image.cell(Field::Focal), "800.0 mm");
        assert_eq!(image.cell(Field::FNumber), "f/5.00");
        assert_eq!(image.cell(Field::ElectronGain), "1.2 e⁻/ADU");
        assert_eq!(image.cell(Field::Wcs), "No");
    }

    #[test]
    fn fits_observation_preserves_instrument_names_and_numeric_exposure() {
        let header = [
            "SIMPLE  = T",
            "BITPIX  = 8",
            "NAXIS   = 2",
            "NAXIS1  = 1",
            "NAXIS2  = 1",
            "TELESCOP= 'West / 2' / Optical tube",
            "FILTER  = 'O-III   '",
            "EXPTIME = 0.125",
            "OBJCTRA = '12:30:00'",
            "OBJCTDEC= '-00 30 00'",
            "INSTRUME= 'Sensor A'",
            "DATE-OBS= '2026-10-10T20:16:00'",
            "TOTEXP  = 600",
            "NCOMBINE= 48",
            "F-RATIO = 5",
            "CCD-TEMP= -14.6",
            "XBINNING= 2",
            "YBINNING= 3",
            "GAIN    = 100",
            "OFFSET  = 20",
            "CTYPE1  = 'RA---TAN'",
            "CTYPE2  = 'DEC--TAN'",
            "CRVAL1  = 187.5",
            "CRVAL2  = -0.5",
            "CRPIX1  = 0.5",
            "CRPIX2  = 0.5",
            "CD1_2   = -1D-3",
            "CD2_1   = 1D-3",
            "END",
        ]
        .map(|card| format!("{card:<80}"))
        .concat();
        let image = record("night.fits", &format!("{header:<2880}{:2880}", " "));
        assert_eq!(image.cell(Field::Telescope), "West / 2");
        assert_eq!(image.count(Field::StackCount), Some(48));
        assert!(image.value(Field::Captured).is_some());
        assert_eq!(image.count(Field::Resolution), Some(1));
        assert_eq!(image.cell(Field::Aspect), "1:1");
        assert_eq!(image.cell(Field::RightAscension), "187.500000°");
        assert_eq!(image.cell(Field::Declination), "-0.500000°");
        assert_eq!(image.cell(Field::SensorTemp), "-14.6 °C");
        assert_eq!(image.cell(Field::Integration), "600 s");
        assert_eq!(image.cell(Field::Binning), "2 × 3");
        assert_eq!(image.cell(Field::PixelScale), "3.6000″/px");
        assert_eq!(image.cell(Field::Wcs), "Yes");
        assert_eq!(image.cell(Field::Filter), "O-III");
        assert_eq!(image.value(Field::Exposure), Some(&Value::Signed(125_000)));
    }

    #[test]
    fn array_properties_follow_declared_axes_coverage_and_storage() {
        let xml = r#"{"zarr_format":3,"node_type":"array","shape":[7,2,3],"data_type":"float32","dimension_names":["time","lat","lon"],"codecs":[{"name":"bytes"},{"name":"zstd"}],"attributes":{"units":"K","geospatial_lat_min":-50,"geospatial_lon_max":"10","time_coverage_start":"2024-06-01T00:00:00Z","time_coverage_end":"2024-06-07T00:00:00Z"}}"#;
        let z = record("zarr.json", xml);
        assert_eq!(z.count(Field::Rank), Some(3));
        assert_eq!(z.count(Field::TimeSteps), Some(7));
        assert_eq!(z.cell(Field::Compression), "zstd");
        assert_eq!(z.cell(Field::Units), "K");
        assert_eq!(z.cell(Field::South), "-50.00000°");
        assert_eq!(z.cell(Field::East), "10.00000°");
        assert!(
            z.value(Field::TrackStart).is_some()
                && z.value(Field::TrackEnd) > z.value(Field::TrackStart)
        );
        let nc = fixture_summary("tide.nc");
        assert!(nc.cell(Field::DatasetNames).contains("surge"));
        assert!(nc.count(Field::TimeSteps).is_some());
        assert!(!nc.cell(Field::Units).is_empty());
        assert_eq!(nc.cell(Field::Compression), "None");
        let npz = fixture_summary("surface.npz");
        assert!(!npz.cell(Field::Compression).is_empty());
        assert_eq!(npz.value(Field::TimeSteps), None);
    }

    #[test]
    fn zarr_directory_uses_only_the_enumerated_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sensor.zarr");
        std::fs::create_dir(&path).unwrap();
        let index = path.join(".zarray");
        let header = r#"{"zarr_format":2,"shape":[2,32],"chunks":[2,32],"dtype":"<i4","compressor":null,"fill_value":0,"filters":null,"order":"C"}"#;
        std::fs::write(&index, header).unwrap();
        std::os::unix::fs::symlink("/dev/null", path.join("0.0")).unwrap();
        let store = entry(&path);
        assert!(super::super::eligible(&store));
        let summary = load(&store, &false.into()).unwrap();
        assert_eq!(summary.cell(Field::Elements), "64");
        assert_eq!(summary.count(Field::Rank), Some(2));
        assert_eq!(summary.cell(Field::Compression), "None");
        std::fs::write(&index, header.replace("32", "16")).unwrap();
        assert!(load(&store, &false.into()).is_err());
        let changed = entry(&path);
        assert_ne!(super::super::key(&store), super::super::key(&changed));
        assert_eq!(
            load(&changed, &false.into()).unwrap().cell(Field::Elements),
            "32"
        );
    }

    #[test]
    fn track_stats_preserve_segment_gaps_and_sensor_samples() {
        let gpx = record(
            "ride.gpx",
            r#"<gpx xmlns="http://www.topografix.com/GPX/1/1">
        <trk><type>Ride</type><trkseg>
        <trkpt lat="0" lon="0"><ele>40</ele><time>2020-01-01T00:00:00Z</time><extensions><hr>120</hr><cad>87</cad><power>200</power></extensions></trkpt>
        <trkpt lat="0" lon="0.001"><ele>60</ele><time>2020-01-01T00:01:00Z</time><extensions><hr>100</hr></extensions></trkpt>
        </trkseg><trkseg>
        <trkpt lat="1" lon="1"><ele>10</ele><time>2020-01-01T01:00:00Z</time></trkpt>
        <trkpt lat="1" lon="1"><ele>5</ele><time>2020-01-01T01:01:00Z</time></trkpt>
        </trkseg></trk></gpx>"#,
        );
        assert_eq!(gpx.cell(Field::Crs), "WGS 84");
        assert_eq!(gpx.cell(Field::Sport), "Ride");
        assert_eq!(gpx.cell(Field::Descent), "5.0 m");
        assert_eq!(gpx.cell(Field::Ascent), "20.0 m");
        assert_eq!(gpx.cell(Field::MaxHeart), "120.0 bpm");
        assert_eq!(gpx.cell(Field::MeanHeart), "110.0 bpm");
        assert_eq!(gpx.cell(Field::MeanPower), "200.0 W");
        assert_eq!(gpx.cell(Field::MeanCadence), "87.0 /min");
        assert_eq!(gpx.count(Field::MovingTime), Some(60));
        assert_eq!(gpx.cell(Field::MeanSpeed), "3.3 km/h");
        assert_eq!(gpx.cell(Field::TopSpeed), "6.7 km/h");
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/geography");
        let fit = copy_summary(&base, "harbor.fit");
        assert!(!fit.cell(Field::MeanHeart).is_empty());
        assert!(!fit.cell(Field::MeanCadence).is_empty());
        let tcx = copy_summary(&base, "harbor.tcx");
        assert_eq!(tcx.cell(Field::Sport), "Running");
    }

    #[test]
    fn geography_columns_show_source_dates_and_counts() {
        let folder = tempfile::tempdir().unwrap();
        let gpx = folder.path().join("harbor.gpx");
        let geojson = folder.path().join("harbor.geojson");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/geography");
        std::fs::copy(fixture.join("harbor.gpx"), &gpx).unwrap();
        std::fs::copy(fixture.join("harbor.geojson"), &geojson).unwrap();
        let cancel = AtomicBool::new(false);
        let dated_entry = entry(&gpx);
        assert_eq!(sorting::family(&dated_entry), Category::Gps);
        let track = load(&dated_entry, &cancel).unwrap();
        assert_eq!(
            track.value(Field::Duration),
            Some(&Value::Number(1_500_000))
        );
        assert!(matches!(
            track.value(Field::Distance),
            Some(Value::Signed(1..))
        ));
        assert_eq!(track.cell(Field::TrackStart), "2026-11-09 15:00:00 UTC");
        assert_eq!(track.cell(Field::TrackEnd), "2026-11-09 15:25:00 UTC");
        let shapes = load(&entry(&geojson), &cancel).unwrap();
        assert_eq!(shapes.value(Field::TrackStart), None);
        assert_eq!(shapes.value(Field::TrackEnd), None);
        assert_eq!(
            shapes.value(Field::Latitude),
            Some(&Value::Signed(47_620_000))
        );
        assert_eq!(
            shapes.value(Field::Longitude),
            Some(&Value::Signed(-122_350_000))
        );
        assert_eq!(shapes.value(Field::Shapes), Some(&Value::Number(3)));
        assert_eq!(shapes.value(Field::Positions), Some(&Value::Number(15)));
        assert!(matches!(
            shapes.value(Field::Distance),
            Some(Value::Signed(1..))
        ));
        let pin = record(
            "pin.geojson",
            r#"{"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},"properties":{}}"#,
        );
        assert!(pin.value(Field::Distance).is_none());
    }

    #[test]
    fn header_only_photos_provide_dimensions_without_decodable_pixels() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("header.png");
        image::RgbImage::new(48, 32).save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..33]).unwrap();
        assert!(image::open(&path).is_err());
        let summary = load(&entry(&path), &AtomicBool::new(false)).unwrap();
        assert_eq!(
            (summary.cell(Field::Width), summary.cell(Field::Height)),
            ("48", "32")
        );
        assert!(summary.value(Field::Pixels) == Some(&Value::Number(1536)));
        assert_eq!(summary.cell(Field::Pixels), "1536 px");
        assert_eq!(summary.cell(Field::Resolution), "48 × 32");
        assert_eq!(summary.cell(Field::Orientation), "Landscape");
        assert_eq!(summary.cell(Field::Aspect), "3:2");
    }

    #[test]
    fn camera_settings_and_display_coordinates_keep_numeric_sort_keys() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("dune_orm.jpg");
        little_clip_core::gallery_image::metadata::test_support::write_gps_jpeg(
            &file,
            [b'S', 0, 0, 0],
            [b'W', 0, 0, 0],
        )
        .unwrap();
        let mut jpg = std::fs::read(&file).unwrap();
        let xml=br#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:c="urn:test"><c:a c:Rating="3" c:ExposureTime="1/250" c:ISO="160" c:FNumber="28/10" c:Label="Blue" c:City="Test city" c:Temperature="5000"/></x:xmpmeta>"#;
        jpg.extend_from_slice(xml);
        std::fs::write(&file, jpg).unwrap();
        let info = load(&entry(&file), &false.into()).unwrap();
        assert_eq!(
            info.value(Field::Longitude),
            Some(&Value::Signed(-70_500_000))
        );
        assert_eq!(info.cell(Field::HasGps), "Yes");
        assert_eq!(info.cell(Field::City), "Test city");
        assert_eq!(info.cell(Field::Exposure), "1/250 s");
        assert_eq!(info.value(Field::Exposure), Some(&Value::Signed(4000)));
        assert_eq!(info.cell(Field::Aperture), "f/2.8");
        assert_eq!(info.cell(Field::ColorLabel), "Blue");
        assert_eq!(info.cell(Field::Kelvin), "5000 K");
        assert!(info.cell(Field::Packing).contains("roughness"));
    }

    #[test]
    fn vtf_frames_and_encoding_survive_large_resource_dictionaries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("anim.vtf");
        let mut bytes = vec![0u8; 160 + 3 * 8];
        bytes[..4].copy_from_slice(b"VTF\0");
        for (at, v) in [
            (4, 7),
            (8, 5),
            (12, 160),
            (16, 4),
            (18, 4),
            (24, 3),
            (52, 13),
            (56, 1),
            (63, 1),
            (68, 10),
            (152, 48),
            (156, 160),
        ] {
            bytes[at] = v;
        }
        std::fs::write(&path, bytes).unwrap();
        let row = load(&entry(&path), &false.into()).unwrap();
        assert_eq!(row.count(Field::Frames), Some(3));
        assert!(row.cell(Field::TextureFormat).contains("BC1"));
    }

    #[test]
    fn companion_nav_is_identity_checked_and_part_of_the_metadata_key() {
        let dir = tempfile::tempdir().unwrap();
        let map = dir.path().join("arena.bsp");
        let nav = dir.path().join("arena.nav");
        let bsp = include_bytes!("../../../../clip-file-formats/tests/fixtures/valve/atrium.bsp");
        std::fs::write(&map, bsp).unwrap();
        let single = entry(&map);
        let mut bytes = Vec::new();
        for n in [0xfeed_faceu32, 16, 0, bsp.len() as u32] {
            bytes.extend(n.to_le_bytes());
        }
        bytes.extend([0; 12]); // no places, areas or ladders
        std::fs::write(&nav, &bytes).unwrap();
        let paired = entry(&map);
        assert_ne!(super::super::key(&single), super::super::key(&paired));
        assert_eq!(
            load(&paired, &false.into()).unwrap().count(Field::NavAreas),
            Some(0)
        );
        let other = dir.path().join("old.nav");
        std::fs::rename(&nav, &other).unwrap();
        std::os::unix::fs::symlink(other, &nav).unwrap();
        assert!(paired.game_companion_bytes().is_none());
        assert!(entry(&map).game_companion_revision().is_none());
    }

    #[test]
    fn valve_map_headers_and_top_level_shader_values_drive_columns() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/valve");
        for (path, engine, version) in [
            ("atrium.vmf", "Hammer", "400"),
            ("atrium.bsp", "Source", "20"),
            ("courtyard.bsp", "GoldSrc", "30"),
        ] {
            let row = copy_summary(&root, path);
            assert_eq!(row.cell(Field::Title), "Courtyard");
            assert_eq!(row.cell(Field::GameEngine), engine);
            assert_eq!(row.cell(Field::Version), version);
        }
        let row = record(
            "a.vmt",
            r#"LightmappedGeneric { "$SurfaceProp" "Metal" Proxies { "$surfaceprop" "other" } }"#,
        );
        assert_eq!(row.cell(Field::ShaderName), "LightmappedGeneric");
        assert_eq!(row.cell(Field::SurfaceProp), "Metal");
        let row = record(
            "a.vmf",
            r#"world { solid { side { "lightmapscale" "16" } side { "lightmapscale" "8" } } }"#,
        );
        assert_eq!(row.count(Field::LightmapScale), Some(8));
        assert_eq!(row.count(Field::BrushCount), Some(1));
    }

    #[test]
    fn textures_sequences_and_special_images_report_the_display_size() {
        for (name, w, h) in [
            ("coast.bpg", 160, 96),
            ("aurora.wdp", 160, 96),
            ("peaks.jxr", 160, 96),
            ("survey.ktx", 32, 32),
            ("harbor.vtf", 64, 64),
            ("beacon.lottie", 200, 200),
            ("bars.dpx", 192, 108),
            ("harbor.heics", 256, 144),
            ("harbor.heifs", 256, 144),
        ] {
            let summary = fixture_summary(name);
            assert_eq!(
                summary.value(Field::Width),
                Some(&Value::Number(w)),
                "{name}"
            );
            assert_eq!(
                summary.value(Field::Height),
                Some(&Value::Number(h)),
                "{name}"
            );
        }
    }

    #[test]
    fn vector_records_and_physical_sizes_include_mislabeled_windows_metafiles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plot.wfm");
        std::fs::write(
            &path,
            include_bytes!("../../../../clip-file-formats/tests/fixtures/harbor.wmf"),
        )
        .unwrap();
        let drawing = entry(&path);
        assert_eq!(sorting::family(&drawing), Category::VectorDesign);
        assert_eq!(
            load(&drawing, &false.into())
                .unwrap()
                .value(Field::DrawingRecords),
            Some(&Value::Number(343))
        );
        for (name, records) in [
            ("harbor.cgm", 139),
            ("harbor.emf", 968),
            ("harbor.wmf", 343),
        ] {
            let summary = fixture_summary(name);
            assert_eq!(
                summary.value(Field::DrawingRecords),
                Some(&Value::Number(records)),
                "{name}"
            );
        }
        assert_eq!(
            fixture_summary("harbor.eps").cell(Field::PaperWidth),
            "480.0 pt"
        );
    }

    #[test]
    fn workflows_count_only_connected_blocks_and_active_inputs() {
        for (name, nodes, links) in [("harbor.sb3", 5, 4), ("harbor.blocks", 6, 5)] {
            let counts = fixture_summary(name);
            assert_eq!(
                counts.value(Field::Nodes),
                Some(&Value::Number(nodes)),
                "{name}"
            );
            assert_eq!(
                counts.value(Field::Links),
                Some(&Value::Number(links)),
                "{name}"
            );
        }
    }

    #[test]
    fn sampled_audio_is_opt_in_and_separate_from_saved_loudness() {
        let (_dir, path) =
            little_clip_core::audio::test_support::generate_fixture_wav("onset", 0.75);
        let row = entry(&path);
        let token = AtomicBool::new(false);
        let mut choices = Choices::default();
        let normal = with_choices(&row, &choices, &token).unwrap();
        for field in [Field::PitchHz, Field::SampleLufs, Field::SamplePeak] {
            assert!(normal.value(field).is_none());
            choices.edit(Category::Audio, super::super::ColumnEdit::Show(field, true));
        }
        let result = with_choices(&row, &choices, &token).unwrap();
        assert!(result.value(Field::SampleLufs).is_some(), "{result:?}");
        assert!(result.value(Field::SamplePeak).is_some());
        assert!(result.value(Field::Integrated).is_none());
        let pitch = result.cell(Field::PitchHz);
        assert!(
            pitch.starts_with("≈440.") || pitch.starts_with("≈880."),
            "{pitch}"
        );
    }

    #[test]
    fn sampled_video_fields_require_a_column_request_and_use_the_held_movie() {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/video/playback-tracks.mkv");
        let folder = tempfile::tempdir().unwrap();
        let movie = folder.path().join("tracks.mkv");
        std::fs::copy(source, &movie).unwrap();
        let row = entry(&movie);
        let token = AtomicBool::new(false);
        let mut choices = Choices::default();
        let normal = with_choices(&row, &choices, &token).unwrap();
        assert!(normal.value(Field::Speech).is_none() && normal.value(Field::Cuts).is_none());
        for field in [Field::Speech, Field::Cuts] {
            choices.edit(Category::Video, super::super::ColumnEdit::Show(field, true));
        }
        let sample = with_choices(&row, &choices, &token).unwrap();
        assert!(sample.value(Field::Speech).is_some(), "{sample:?}");
        assert!(sample.value(Field::Cuts).is_some(), "{sample:?}");
    }

    #[test]
    fn caption_spans_exclude_initial_silence_and_include_overlaps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.es.srt");
        std::fs::write(
            &path,
            "1\n00:00:03,500 --> 00:00:06,000\nOne\n\n2\n00:00:04,000 --> 00:00:05,000\nTwo\n",
        )
        .unwrap();
        let out = load(&entry(&path), &AtomicBool::new(false)).unwrap();
        assert_eq!(out.count(Field::Cues), Some(2));
        assert_eq!(out.count(Field::Duration), Some(2500));
        assert_eq!(out.cell(Field::Language), "es (name)");
    }

    #[test]
    fn ordinary_books_and_video_headers_share_their_existing_source_readers() {
        assert_eq!(
            fixture_summary("harbor.xps").value(Field::Pages),
            Some(&Value::Number(2))
        );
        let directory = tempfile::tempdir().unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures");
        for (source, name) in [
            ("ebooks/journey.epub", "book.epub"),
            ("video/with-cover.mp4", "video.mp4"),
        ] {
            let path = directory.path().join(name);
            std::fs::copy(fixtures.join(source), &path).unwrap();
            let summary = load(&entry(&path), &AtomicBool::new(false)).unwrap();
            if name.ends_with("epub") {
                assert_eq!(summary.cell(Field::Title), "A Small Journey");
                assert_eq!(summary.count(Field::TocDepth), Some(1));
                assert_eq!(summary.count(Field::Chapters), Some(2));
                assert_eq!(summary.count(Field::Illustrations), Some(1));
                assert_eq!(summary.cell(Field::Author), "Example Author");
                assert_eq!(summary.cell(Field::Language), "en");
                assert!(summary.value(Field::Pages).is_none());
            } else {
                assert_eq!(
                    (summary.cell(Field::Width), summary.cell(Field::Height)),
                    ("160", "90")
                );
                assert!(!summary.cell(Field::Codec).is_empty());
                assert!(matches!(
                    summary.value(Field::Fps),
                    Some(Value::Signed(1..))
                ));
            }
            assert!(load(&entry(&path), &AtomicBool::new(true)).is_err());
        }
    }
    #[test]
    fn music_projects_and_patches_sort_by_saved_structure() {
        let project = record(
            "simple.rpp",
            "<REAPER_PROJECT 0.1 \"7.0\"\nTEMPO 121.5 4 4\n<TRACK\nNAME \"A\"\n>\n>\n",
        );
        assert_eq!(project.cell(Field::Tempo), "121.5");
        assert_eq!(project.value(Field::Tracks), Some(&Value::Number(1)));
        let patch = fixture_summary("harbor.maxpat");
        assert!(matches!(
            patch.value(Field::Links),
            Some(Value::Number(1..))
        ));
        let preset = record(
            "Studio.vcvm",
            r#"{"plugin":"Synth","model":"Oscillator","author":"Lee","params":[{"id":1,"value":0.5}]}"#,
        );
        assert_eq!(preset.cell(Field::Author), "Lee");
        assert_eq!(preset.cell(Field::Instrument), "Oscillator");
        assert_eq!(preset.value(Field::Parameters), Some(&Value::Number(1)));
        let table = fixture_summary("tide.wt");
        assert_eq!(table.value(Field::Cycles), Some(&Value::Number(6)));
        assert_eq!(table.value(Field::CycleLength), Some(&Value::Number(2048)));
    }

    #[test]
    fn creative_groups_use_source_dimensions_and_indexes() {
        let sketch = fixture_summary("harbor.sketch");
        assert_eq!(sketch.value(Field::Artboards), Some(&Value::Number(1)));
        assert_eq!(sketch.count(Field::Swatches), Some(2));
        assert_eq!(sketch.count(Field::LayoutFonts), Some(1));
        assert_eq!(sketch.count(Field::Components), Some(0));
        let page = fixture_summary("harbor.idml");
        assert_eq!(page.count(Field::Frames), Some(2));
        assert_eq!(page.count(Field::Spreads), Some(1));
        assert_eq!(page.count(Field::Swatches), Some(1));
        assert_eq!(page.count(Field::LayoutFonts), Some(1));
        assert_eq!(page.value(Field::Pages), Some(&Value::Number(2)));
        assert_eq!(page.cell(Field::PaperWidth), "480.0 pt");
        assert_eq!(page.cell(Field::PaperHeight), "650.0 pt");
        let cdr = fixture_summary("harbor.cdr");
        assert_eq!(cdr.value(Field::Pages), Some(&Value::Number(1)));
        let affinity = fixture_summary("harbor.afdesign");
        assert!(affinity.value(Field::Revision).is_some());
        assert!(matches!(
            affinity.value(Field::Version),
            Some(Value::Natural(_))
        ));
        assert!(affinity.value(Field::Width).is_none());
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures");
        for name in [
            "hidden.xcf",
            "layered.kra",
            "layered.ora",
            "composite-16-0.psd",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join(name);
            std::fs::copy(root.join(name), &p).unwrap();
            let info = load(&entry(&p), &false.into()).unwrap();
            assert!(info.value(Field::Width).is_some(), "{name}");
            assert!(info.value(Field::Layers).is_some(), "{name}");
            if name.ends_with(".ora") {
                assert!(info.value(Field::ColorSpace).is_none())
            }
        }
    }

    #[test]
    fn font_headers_skip_programs_and_preserve_numeric_weights() {
        let info = record(
            "Pier.sfd",
            "SplineFontDB: 3.2\nFamilyName: Pier\nWeight: Bold\nItalicAngle: -12.5\nBeginChars: 65536 130\n",
        );
        assert_eq!(info.cell(Field::FontFamily), "Pier");
        assert_eq!(info.cell(Field::Style), "Italic");
        assert_eq!(info.value(Field::Weight), Some(&Value::Number(700)));
        assert_eq!(info.value(Field::Glyphs), Some(&Value::Number(130)));
        let pfa = record(
            "Visible.pfa",
            "%!PS-AdobeFont-1.0\n/FamilyName (Visible face) readonly def\ncurrentfile eexec\n/FamilyName (Body)\n",
        );
        assert_eq!(pfa.cell(Field::FontFamily), "Visible face");
        assert!(pfa.value(Field::Glyphs).is_none());
        assert!(fixture_summary("tiny.pcf").value(Field::Glyphs).is_some());
    }

    #[test]
    fn color_fields_read_headers_without_grading_pixels() {
        let info = record(
            "Chart.cube",
            "# Input color space: Linear\n# Output gamma=Log\nTITLE \"Dawn\"\nDOMAIN_MIN -1 -1 -1\nLUT_3D_SIZE 33\n0 0 0\n",
        );
        assert_eq!(info.cell(Field::Title), "Dawn");
        assert_eq!(info.cell(Field::LutInput), "Linear");
        assert_eq!(info.cell(Field::LutOutput), "Log");
        assert_eq!(info.cell(Field::DomainMin), "-1");
        assert_eq!(info.value(Field::Grid), Some(&Value::Number(33)));
        assert_eq!(info.value(Field::Colors), Some(&Value::Number(35937)));
        let palette = record(
            "Series.gpl",
            "GIMP Palette\nName: Series\n1 2 3 One\n4 5 6 Two\n",
        );
        assert_eq!(palette.cell(Field::Title), "Series");
        assert_eq!(palette.value(Field::Colors), Some(&Value::Number(2)));
    }

    #[test]
    fn pgn_columns_follow_the_first_main_line_and_keep_partial_dates() {
        let game = record(
            "match.pgn",
            r#"[Event "Spring Open"]
[White "B. Player"]
[WhiteElo "1400"]
[Black "A. Player"]
[BlackElo "2222"]
[Date "2025.01.04"]
[EventDate "2024.12.??"]
[ECO "C50"]

1.e4(1. d4)e5 2. Nf3$1 { Comment } Nc6 3.Bc4 1/2-1/2

[Event "Later"]
1.d4 *"#,
        );
        assert_eq!(game.cell(Field::WhitePlayer), "B. Player");
        assert_eq!(game.cell(Field::BlackPlayer), "A. Player");
        assert_eq!(game.count(Field::WhiteElo), Some(1400));
        assert_eq!(game.count(Field::BlackElo), Some(2222));
        assert_eq!(game.cell(Field::Tournament), "Spring Open");
        assert_eq!(game.cell(Field::EventDate), "2024-12");
        assert_eq!(game.cell(Field::Eco), "C50");
        assert_eq!(game.cell(Field::GameResult), "1/2-1/2");
        assert_eq!(game.count(Field::Plies), Some(5));
        let bad = record(
            "unknown.pgn",
            "[White \"?\"]\n[Date \"2023.??.??\"]\n[Result \"*\"]\n1. e4 Qe8",
        );
        assert_eq!(bad.cell(Field::EventDate), "2023");
        assert_eq!(bad.cell(Field::GameResult), "*");
        assert!(bad.value(Field::Plies).is_none());
        assert!(bad.value(Field::WhitePlayer).is_none());
    }

    #[test]
    fn godot_exports_only_describe_the_declared_presets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.godot");
        std::fs::write(
            &path,
            r#"config_version=5
[application]
config/name="Wings"
config/features=PackedStringArray("4.4", "GL Compatibility")
run/main_scene="res://main.tscn"
[editor_plugins]
enabled=PackedStringArray("res://addons/one/plugin.cfg", "res://addons/two/plugin.cfg")
"#,
        )
        .unwrap();
        let presets = dir.path().join("export_presets.cfg");
        std::fs::write(&presets,"[preset.0]\nplatform=\"Web\"\n[preset.0.options]\nplatform=\"ignored\"\n[preset.1]\nplatform=\"Android\"\n").unwrap();
        let before = entry(&path);
        let row = load(&before, &false.into()).unwrap();
        assert_eq!(row.cell(Field::EngineVersion), "4.4");
        assert_eq!(row.count(Field::Dependencies), Some(3));
        assert_eq!(row.count(Field::Plugins), Some(2));
        assert_eq!(row.cell(Field::Platforms), "Android, Web");
        std::fs::write(presets, "[preset.0]\nplatform=\"Linux\"\n").unwrap();
        let after = entry(&path);
        assert_ne!(super::super::key(&before), super::super::key(&after));
        assert_eq!(
            load(&after, &false.into()).unwrap().cell(Field::Platforms),
            "Linux"
        );
    }

    #[test]
    fn godot_projects_count_resource_references_and_scenes_count_nodes() {
        let project = record(
            "project.godot",
            "config_version=5\n[application]\nconfig/name=\"Example\"\nrun/main_scene=\"res://main.tscn\"\n[display]\n",
        );
        assert_eq!(project.cell(Field::Title), "Example");
        assert_eq!(project.cell(Field::Version), "5");
        assert_eq!(project.value(Field::Resources), Some(&Value::Number(1)));
        let scene = record(
            "main.tscn",
            "[gd_scene format=3]\n[node name=\"Main\"]\n[node name=\"Child\" parent=\".\"]\n",
        );
        assert_eq!(scene.value(Field::Entities), Some(&Value::Number(2)));
        assert_eq!(scene.cell(Field::RootNode), "Main");
        assert_eq!(scene.cell(Field::Version), "3");
        let resource = record(
            "shape.tres",
            r#"[gd_resource type="Shape2D" format=3]
[ext_resource type="Texture2D" path="res://map.png" id="1"]
[sub_resource type="Shape2D" id="2"]
[resource]"#,
        );
        assert_eq!(resource.count(Field::Dependencies), Some(1));
        assert_eq!(resource.count(Field::Resources), Some(3));
    }

    #[test]
    fn worlds_keep_folder_controls_and_reject_replaced_level_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let world = dir.path().join("Harbor");
        std::fs::create_dir_all(world.join("region")).unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/minecraft");
        for name in ["level.dat", "region/r.-1.2.mca"] {
            std::fs::copy(fixtures.join(name), world.join(name)).unwrap();
        }
        let folder = entry(&world);
        assert!(folder.directory && super::super::eligible(&folder));
        let s = load(&folder, &false.into()).unwrap();
        assert_eq!(s.value(Field::Regions), Some(&Value::Number(1)));
        let region = load(&entry(&world.join("region/r.-1.2.mca")), &false.into()).unwrap();
        assert!(matches!(
            region.value(Field::Chunks),
            Some(Value::Number(1..))
        ));
        let marker = load(&entry(&world.join("level.dat")), &false.into()).unwrap();
        assert!(marker.value(Field::Regions).is_none());
        std::fs::write(world.join("level.dat"), b"replaced").unwrap();
        assert!(load(&folder, &false.into()).is_err());
        let wad = fixture_summary("harbor.wad");
        assert_eq!(wad.cell(Field::MediaFormat), "PWAD");
        assert_eq!(wad.count(Field::GameGraphics), Some(3));
        assert_eq!(wad.count(Field::GameSounds), Some(0));
        assert!(matches!(wad.value(Field::Maps), Some(Value::Number(1..))));
    }

    #[test]
    fn game_archives_sort_by_resource_directory_without_decoding_payloads() {
        for name in ["level.pk3", "level.pk4"] {
            let info = packed(
                name,
                &[
                    ("textures/sky.DDS", "a"),
                    ("sounds/wind.ogg", "b"),
                    ("textures/wall.TGA", "c"),
                    ("maps/tower.proc", "d"),
                    ("models/tree.md3", "e"),
                    ("music/tower.mid", "f"),
                ],
            );
            assert_eq!(info.count(Field::GameGraphics), Some(2));
            assert_eq!(info.count(Field::GameSounds), Some(2));
            assert_eq!(info.count(Field::Maps), Some(1));
            assert_eq!(info.count(Field::Models), Some(1));
        }
    }

    fn packed(name: &str, members: &[(&str, &str)]) -> Summary {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for &(part, source) in members {
            zip.start_file(part, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(source.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        load(&entry(&path), &false.into()).unwrap()
    }

    #[test]
    fn design_resources_distinguish_definitions_and_placed_instances() {
        let row = packed(
            "ui.sketch",
            &[
                (
                    "document.json",
                    r#"{"pages":[{"_ref":"pages/main"}],"layerTextStyles":{"objects":[{}]}}"#,
                ),
                (
                    "pages/main.json",
                    r#"{"layers":[{"_class":"symbolMaster"},{"_class":"symbolInstance"},{"_class":"symbolInstance"}]}"#,
                ),
            ],
        );
        assert_eq!(row.count(Field::Components), Some(1));
        assert_eq!(row.count(Field::Styles), Some(1));
        let row = packed(
            "book.idml",
            &[
                ("designmap.xml", "<Document/>"),
                (
                    "Resources/Fonts.xml",
                    "<Fonts><FontFamily Name='Ada'><Font Name='Bold'/><Font Name='Regular'/></FontFamily></Fonts>",
                ),
                (
                    "Resources/Styles.xml",
                    "<Styles><ParagraphStyle/><CharacterStyle/></Styles>",
                ),
                (
                    "Spreads/Spread_A.xml",
                    "<Spread><Page/><TextFrame/></Spread>",
                ),
                (
                    "MasterSpreads/MasterSpread_B.xml",
                    "<MasterSpread><Page/><TextFrame/></MasterSpread>",
                ),
            ],
        );
        assert_eq!(row.count(Field::LayoutFonts), Some(1));
        assert_eq!(row.count(Field::Styles), Some(2));
        assert_eq!(row.count(Field::Frames), Some(1));
        assert_eq!(row.count(Field::Spreads), Some(1));
    }

    #[test]
    fn boot_hints_require_valid_partition_entries_or_an_optical_catalog() {
        let mut data = vec![0u8; 4096];
        data[510..512].copy_from_slice(&[0x55, 0xaa]);
        data[446] = 0x80;
        data[450] = 0x83;
        data[454] = 1;
        data[458] = 2;
        let img = record("mbr.img", &data);
        assert_eq!(img.cell(Field::PartitionTable), "MBR");
        assert_eq!(img.cell(Field::Bootable), "Yes");
        assert_eq!(img.cell(Field::EfiPartition), "No");
        assert!(img.value(Field::ElTorito).is_none());

        let mut iso = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../clip-file-formats/tests/fixtures/harbor.iso"),
        )
        .unwrap();
        let marker = b"\0CD001\x01EL TORITO SPECIFICATION";
        let descriptor = &mut iso[17 * 2048..18 * 2048];
        descriptor.fill(0);
        descriptor[..marker.len()].copy_from_slice(marker);
        descriptor[71] = 20;
        let catalog = 20 * 2048;
        let c = &mut iso[catalog..catalog + 2048];
        c.fill(0);
        c[0] = 1;
        c[30..32].copy_from_slice(&[0x55, 0xaa]);
        c[28..30].copy_from_slice(&0x55aau16.to_le_bytes());
        c[64] = 0x91;
        c[65] = 0xef;
        c[66] = 1;
        c[96] = 0x88;
        c[104] = 22;
        let boot = record("live.iso", &iso);
        assert_eq!(boot.cell(Field::Bootable), "Yes");
        assert_eq!(boot.cell(Field::ElTorito), "Yes");
        iso[catalog + 28] ^= 1;
        assert!(record("damaged.iso", &iso).value(Field::ElTorito).is_none());
    }

    #[test]
    fn loose_package_members_only_request_file_attributes() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["loose.install", "loose.BUILDINFO", "loose.pkginfo"] {
            let path = dir.path().join(name);
            std::fs::write(&path, "invalid package").unwrap();
            let e = entry(&path);
            assert_eq!(sorting::family(&e), Category::Application);
            assert!(!supported(&e));
            let mut choices = Choices::default();
            choices.edit(
                Category::Application,
                super::super::ColumnEdit::Show(Field::Inode, true),
            );
            let info = super::super::attributes::Lookup::default()
                .read(&e, &choices, &false.into())
                .unwrap();
            assert!(info.value(Field::Inode).is_some());
            assert!(info.value(Field::PackageName).is_none());
        }
    }

    #[test]
    fn application_sorting_separates_build_platform_dependencies_and_permissions() {
        let xml = r#"<manifest xmlns:a="http://schemas.android.com/apk/res/android"
                package="test.app" a:versionCode="4096" a:versionName="1.9">
                <uses-sdk a:minSdkVersion="23" a:targetSdkVersion="34"/>
                <uses-permission a:name="net"/>
                <application>
                    <uses-library a:name="support"/>
                    <uses-native-library a:name="map" a:required="false"/>
                </application>
            </manifest>"#;
        let app = packed(
            "phone.apk",
            &[
                ("AndroidManifest.xml", xml),
                ("lib/x86/libfoo.so", "abc"),
                ("lib/arm64-v8a/libfoo.so", "defg"),
                ("res/drawable/icon.png", "bad"),
            ],
        );
        assert_eq!(app.cell(Field::PackageName), "test.app");
        assert_eq!(app.cell(Field::Version), "1.9");
        assert_eq!(app.cell(Field::BuildNumber), "4096");
        assert_eq!(app.cell(Field::MinimumOs), "23");
        assert_eq!(app.cell(Field::Architecture), "arm64-v8a, x86");
        assert_eq!(app.count(Field::Dependencies), Some(1));
        assert_eq!(app.count(Field::InstalledSize), Some(xml.len() as u64 + 10));

        let windows = r#"<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10">
            <Identity Name="atlas" Version="2.0.234.0" Publisher="CN=Atlas" ProcessorArchitecture="x64"/>
            <Dependencies>
                <PackageDependency Name="A" MinVersion="4.1.0.0"/>
                <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.10240.0" MaxVersionTested="10.0.22000.0"/>
            </Dependencies></Package>"#;
        for name in ["demo.appx", "demo.msix"] {
            let app = packed(name, &[("AppxManifest.xml", windows)]);
            assert_eq!(app.cell(Field::Architecture), "x64");
            assert_eq!(app.cell(Field::BuildNumber), "234");
            assert_eq!(app.cell(Field::MinimumOs), "10.0.10240.0");
            assert_eq!(app.count(Field::Dependencies), Some(1));
        }
    }

    #[test]
    fn application_columns_keep_java_and_extension_versions_distinct() {
        let manifest = concat!(
            "Manifest-Version: 1.0\nImplementation-Title: Tide\n",
            "Implementation-Version: 11.1-alpha\nImplementation-Vendor: Coast\n",
            "Class-Path: lib/a.jar lib/b.jar\nBuild-Jdk: 21\n\n",
        );
        for name in ["chart.jar", "chart.war", "chart.ear"] {
            let java = packed(
                name,
                &[("META-INF/MANIFEST.MF", manifest), ("lib/a.jar", "test")],
            );
            assert_eq!(java.cell(Field::PackageName), "Tide");
            assert_eq!(java.cell(Field::Version), "11.1-alpha");
            assert_eq!(java.cell(Field::Vendor), "Coast");
            assert!(java.value(Field::BuildNumber).is_none());
            assert!(java.value(Field::MinimumOs).is_none());
            assert_eq!(java.count(Field::Dependencies), Some(2));
        }
        let extension = packed(
            "index.xpi",
            &[(
                "manifest.json",
                r#"{
            "manifest_version":3,"name":"Index","version":"8","minimum_chrome_version":"87",
            "browser_specific_settings":{"gecko":{"strict_min_version":"96.0"}}
        }"#,
            )],
        );
        assert_eq!(extension.cell(Field::MinimumOs), "96.0");
        assert_eq!(extension.cell(Field::Version), "8");
    }

    #[test]
    fn installer_metadata_routes_compound_arch_suffixes() {
        use std::io::Write;
        let mut tar = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        let fields=b"pkgname = harbor\npkgver = 9.1-3\ndepend = map\ndepend = tile\noptdepend = other\nsize = 7654\nlicense = MIT\nlicense = ISC\n";
        header.set_mode(0o644);
        header.set_size(fields.len() as u64);
        tar.append_data(&mut header, ".PKGINFO", fields.as_slice())
            .unwrap();
        let source = tar.into_inner().unwrap();
        let mut xz = xz2::write::XzEncoder::new(Vec::new(), 1);
        xz.write_all(&source).unwrap();
        let zst = zstd::stream::encode_all(source.as_slice(), 1).unwrap();
        for (name, data) in [
            ("file.PKG.TAR.XZ", xz.finish().unwrap()),
            ("other.pkg.tar.zst", zst),
        ] {
            let row = record(name, &data);
            assert_eq!(row.cell(Field::PackageName), "harbor");
            assert_eq!(row.cell(Field::BuildNumber), "3");
            assert_eq!(row.count(Field::Dependencies), Some(2));
            assert_eq!(row.count(Field::InstalledSize), Some(7654));
            assert_eq!(row.cell(Field::License), "MIT, ISC");
        }
    }

    #[test]
    fn installer_metadata_reads_debian_control_without_opening_the_payload() {
        let r = fixture_summary("harbor.deb");
        assert_eq!(r.cell(Field::PackageName), "harbor");
        assert_eq!(r.cell(Field::Version), "1.3-2");
        assert_eq!(r.cell(Field::BuildNumber), "2");
        assert_eq!(r.cell(Field::Architecture), "all");
        assert_eq!(r.cell(Field::Description), "Harbor vector sketchbook");
        assert_eq!(r.count(Field::Dependencies), Some(1));
        assert!(r.value(Field::InstalledSize).is_none());
    }

    #[test]
    fn virtual_disk_allocation_and_hardware_come_from_the_current_file() {
        let disk = record(
            "part.vmdk",
            r#"version=2
createType="monolithicFlat"
ddb.virtualHWVersion = "19"
RW 4096 FLAT "no-such-file" 0"#,
        );
        assert_eq!(disk.cell(Field::Version), "2");
        assert_eq!(disk.cell(Field::Allocation), "monolithicFlat");
        assert_eq!(disk.cell(Field::HardwareVersion), "19");
        assert_eq!(disk.count(Field::Capacity), Some(2 << 20));
        assert!(disk.count(Field::Allocated).is_some());
        let vm = record(
            "test.vbox",
            r#"<VirtualBox version="1.19"><Machine name="Demo"><Hardware version="2"/><Snapshot><Hardware version="1"/><Snapshot/></Snapshot></Machine></VirtualBox>"#,
        );
        assert_eq!(vm.count(Field::Snapshots), Some(2));
        assert_eq!(vm.cell(Field::HardwareVersion), "2");
        let ovf = record(
            "test.ovf",
            r#"<Envelope><VirtualSystem id="a"><VirtualHardwareSection><System><VirtualSystemType>vmx-13</VirtualSystemType></System></VirtualHardwareSection></VirtualSystem></Envelope>"#,
        );
        assert_eq!(ovf.cell(Field::HardwareVersion), "vmx-13");
        assert!(ovf.count(Field::Snapshots).is_none());
    }

    #[test]
    fn torrent_fields_hash_exact_info_bytes_and_hide_tracker_secrets() {
        let info =
            "d6:lengthi3e4:name1:a12:piece lengthi4e6:pieces20:xxxxxxxxxxxxxxxxxxxx7:privatei1ee";
        let url = "https://user:key@example.org:8080/private/passkey?token=fake";
        let raw = format!(
            "d8:announce{}:{url}13:announce-listll{}:{url}el{}:{url}ee10:created by4:Demo13:creation datei1e4:info{info}e",
            url.len(),
            url.len(),
            url.len()
        );
        let s = record("meta.torrent", &raw);
        assert_eq!(s.cell(Field::ContentName), "a");
        assert_eq!(
            s.cell(Field::InfoSha1),
            "98aee37d3cc9be892549c1555e74500775551e02"
        );
        assert!(s.value(Field::InfoSha256).is_none());
        assert_eq!(s.cell(Field::TrackerOrigin), "https://example.org:8080");
        assert_eq!(s.count(Field::TrackerTiers), Some(2));
        assert_eq!(s.cell(Field::TorrentCreated), "1970-01-01 00:00:01 UTC");
        assert_eq!(s.cell(Field::SavedWith), "Demo");
        assert_eq!(s.cell(Field::Private), "Yes");
        assert_eq!(s.count(Field::PieceSize), Some(4));
        assert_eq!(s.count(Field::Payload), Some(3));
        assert_eq!(s.count(Field::PackageCount), Some(1));
        assert_eq!(s.count(Field::Pieces), Some(1));
        let data = format!(
            "d4:infod9:file treed1:ad0:d6:lengthi3e11:pieces root32:{}eee12:meta versioni2e4:name1:a12:piece lengthi16384eee",
            "r".repeat(32)
        );
        let v2 = record("public.torrent", &data);
        assert_eq!(
            v2.cell(Field::InfoSha256),
            "a1fd7a277a63275e05b3339544853d3ae0a7099f6614465b21a019e7042746d1"
        );
        assert!(v2.value(Field::InfoSha1).is_none());
        assert_eq!(v2.cell(Field::Private), "No");
        assert!(v2.value(Field::TrackerOrigin).is_none());
    }

    #[test]
    #[ignore = "requires the archive worker, bubblewrap and 7-Zip"]
    fn packed_archive_flags_match_the_verified_listing() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let dir = tempfile::tempdir().unwrap();
        for (source, name, solid) in [
            ("comic.cb7", "bundle.7z", "Yes"),
            ("comic.cbr", "bundle.rar", "No"),
        ] {
            let file = dir.path().join(name);
            std::fs::copy(fixtures.join(source), &file).unwrap();
            let row = load(&entry(&file), &false.into()).unwrap();
            assert_eq!(row.count(Field::PackageCount), Some(3));
            assert_eq!(row.cell(Field::SolidArchive), solid, "{name}");
            assert_eq!(row.cell(Field::Encrypted), "No");
            if name.ends_with(".7z") {
                assert_eq!(row.cell(Field::Compression), "LZMA");
                assert_eq!(row.cell(Field::Integrity), "CRC32");
            } else {
                assert_eq!(row.cell(Field::Multipart), "No");
            }
        }
    }

    #[test]
    fn archive_stream_counts_are_only_published_for_complete_inventories() {
        use std::io::Write;
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(b"plain words").unwrap();
        let gzip = gzip.finish().unwrap();
        let s = record("sample.gz", &gzip);
        assert_eq!(s.cell(Field::Compression), "Deflate");
        assert_eq!(s.cell(Field::Integrity), "CRC32");
        assert_eq!(s.count(Field::Unpacked), Some(11));
        let mut large = gzip;
        large.resize((4 << 20) + 1, 0);
        let s = record("large.gz", &large);
        assert_eq!(s.cell(Field::Integrity), "CRC32");
        assert!(s.value(Field::PackageCount).is_none());
        assert!(s.value(Field::Unpacked).is_none());
        assert!(s.value(Field::Ratio).is_none());
    }

    #[test]
    fn zip_fields_read_only_encryption_headers() {
        // A dummy payload deliberately cannot be opened. Keep the local and
        // central headers in sync and change only the metadata under test.
        use std::io::{Cursor, Write};
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut options = zip::write::FullFileOptions::default();
        options
            .add_extra_field(0xfafa, [2, 0, b'A', b'E', 3, 8, 0], false)
            .unwrap();
        zip.start_file("sample.txt", options).unwrap();
        zip.write_all(b"test").unwrap();
        let mut data = zip.finish().unwrap().into_inner();
        let central = data.windows(4).position(|b| b == b"PK\x01\x02").unwrap();
        for i in [6, central + 8] {
            data[i] |= 1;
        }
        let legacy = record("legacy.zip", &data);
        assert_eq!(legacy.cell(Field::Cipher), "ZipCrypto");
        for i in [8, central + 10] {
            data[i] = 99;
        }
        for i in [30 + 10, central + 46 + 10] {
            assert_eq!(&data[i..i + 2], &[0xfa, 0xfa]);
            data[i..i + 2].copy_from_slice(&0x9901u16.to_le_bytes());
        }
        let modern = record("modern.zip", &data);
        assert_eq!(modern.cell(Field::Encrypted), "Yes");
        assert_eq!(modern.cell(Field::Cipher), "AES-256");
        assert_eq!(modern.cell(Field::Compression), "Deflate");
        assert_eq!(modern.cell(Field::Integrity), "HMAC-SHA1");
        assert_eq!(modern.count(Field::Unpacked), Some(4));
    }

    #[test]
    fn archive_totals_exclude_directory_entries_and_use_numeric_sizes() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bundle.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.set_comment("Archive sample").unwrap();
        zip.add_directory("set/", options).unwrap();
        for name in ["set/a", "set/b"] {
            zip.start_file(name, options).unwrap();
            zip.write_all(&[1; 4000]).unwrap();
        }
        zip.finish().unwrap();
        let s = load(&entry(&path), &false.into()).unwrap();
        assert_eq!(s.value(Field::Unpacked), Some(&Value::Number(8000)));
        assert_eq!(s.value(Field::PackageCount), Some(&Value::Number(2)));
        assert!(s.cell(Field::Ratio).ends_with('×'));
        assert_eq!(s.count(Field::Directories), Some(1));
        assert_eq!(s.cell(Field::ArchiveComment), "Archive sample");
        assert_eq!(s.cell(Field::HasComment), "Yes");
        assert_eq!(s.cell(Field::Integrity), "CRC32");
        assert_eq!(s.cell(Field::Compression), "Deflate");
        assert_eq!(s.cell(Field::Encrypted), "No");
        assert_eq!(s.cell(Field::Multipart), "No");
        assert_eq!(s.cell(Field::SolidArchive), "No");
        let iso = fixture_summary("harbor.iso");
        assert_eq!(iso.cell(Field::Filesystem), "ISO 9660");
        assert_eq!(iso.value(Field::BlockSize), Some(&Value::Number(2048)));
    }

    #[test]
    fn book_tags_keep_the_primary_identifier_and_nested_navigation() {
        let row = packed(
            "short.epub",
            &[
                ("mimetype", "application/epub+zip"),
                (
                    "META-INF/container.xml",
                    r#"<container><rootfile full-path="main.opf" media-type="application/oebps-package+xml"/></container>"#,
                ),
                (
                    "main.opf",
                    r#"<package unique-identifier="p"><metadata><identifier>old</identifier><identifier id="p">new</identifier><publisher>Example</publisher></metadata><manifest><item id="nav" href="nav.xhtml" properties="nav"/></manifest></package>"#,
                ),
                (
                    "nav.xhtml",
                    "<nav><ol><li>One<ol><li>Two</li></ol></li></ol></nav>",
                ),
            ],
        );
        assert_eq!(row.cell(Field::BookId), "new");
        assert_eq!(row.cell(Field::Publisher), "Example");
        assert_eq!(row.count(Field::TocDepth), Some(2));
        let fb2 = fixture_summary("harbor.fb2");
        assert_eq!(fb2.count(Field::Illustrations), Some(1));
    }

    #[test]
    #[ignore = "requires bubblewrap, Poppler and DjVuLibre"]
    fn saved_text_layers_are_checked_on_request() {
        let pdf = include_bytes!(
            "../../../../little-clip-core/tests/fixtures/notebooks/xournal/cjk/测试.pdf"
        );
        let djvu = include_bytes!("../../../../clip-file-formats/tests/fixtures/shore.djvu");
        for (name, bytes, label) in [
            ("read.pdf", &pdf[..], "Yes"),
            ("scan.djvu", &djvu[..], "No"),
        ] {
            let row = requested(name, bytes, Category::Book, Field::TextLayer);
            assert_eq!(row.cell(Field::TextLayer), label, "{row:?}");
        }
    }

    #[test]
    fn numbered_editions_keep_variants_next_to_their_issue() {
        let labels = [
            "-1",
            "0",
            "#1",
            "2",
            "02A",
            "2B",
            "2.12",
            "2.5",
            "10",
            "Annual 2",
            "Annual 10",
        ];
        for key in [Field::Issue, Field::ComicVolume, Field::SeriesIndex] {
            let rows = labels.map(|label| {
                let mut row = Summary::default();
                row.text(key, label);
                assert_eq!(row.cell(key), label);
                row
            });
            for pair in rows.windows(2) {
                assert!(pair[0].value(key) < pair[1].value(key), "{key:?} {pair:?}");
            }
        }
    }

    #[test]
    fn credits_use_a_unique_record_and_keep_nonnumeric_issue_labels() {
        let row = packed(
            "pages.cbz",
            &[
                ("p.jpg", ""),
                (
                    "meta/ComicInfo.xml",
                    r#"<ComicInfo><Series>S</Series><Number>02.5</Number><Volume>1</Volume><Writer>A</Writer><Penciller>B</Penciller><Colorist>C</Colorist><Letterer>D</Letterer><CoverArtist>E</CoverArtist><Imprint>F</Imprint><AgeRating>G</AgeRating></ComicInfo>"#,
                ),
            ],
        );
        assert_eq!(row.count(Field::Pages), Some(1));
        assert_eq!(row.cell(Field::Series), "S");
        assert!(matches!(
            row.value(Field::Issue),
            Some(Value::Numbered(2_500_000, _))
        ));
        assert_eq!(row.cell(Field::Issue), "02.5");
        for field in [
            Field::ComicVolume,
            Field::Writer,
            Field::Penciller,
            Field::Colorist,
            Field::Letterer,
            Field::CoverArtist,
            Field::Imprint,
            Field::AgeRating,
        ] {
            assert!(row.value(field).is_some(), "{field:?}");
        }
        let special = "<ComicInfo><Number>Holiday</Number><Volume>-1</Volume></ComicInfo>";
        let row = packed("extra.cbz", &[("ComicInfo.xml", special)]);
        assert_eq!(row.cell(Field::Issue), "Holiday");
        assert!(row.value(Field::ComicVolume).is_none());
        let both = packed(
            "issues.cbz",
            &[
                ("first/ComicInfo.xml", special),
                ("second/ComicInfo.xml", special),
                ("page.jpg", ""),
            ],
        );
        assert_eq!(both.count(Field::Pages), Some(1));
        assert!(both.value(Field::Issue).is_none());
    }

    #[test]
    fn sequential_comic_entries_share_the_metadata_size_guard() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("book.cbt");
        for n in [10, 1 << 20] {
            let mut archive = tar::Builder::new(std::fs::File::create(&path).unwrap());
            let xml = format!(
                "<ComicInfo><Series>Coast</Series>{}</ComicInfo>",
                " ".repeat(n)
            );
            for (name, data) in [("page.png", "page"), ("ComicInfo.xml", xml.as_str())] {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                archive
                    .append_data(&mut header, name, data.as_bytes())
                    .unwrap();
            }
            archive.finish().unwrap();
            let row = load(&entry(&path), &false.into()).unwrap();
            assert_eq!(row.count(Field::Pages), Some(1));
            assert_eq!(row.cell(Field::Series), if n == 10 { "Coast" } else { "" });
        }
    }

    #[test]
    fn counts_comic_pages_from_the_inventory() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["comic.cbz", "comic.cbt", "comic.cbr", "comic.cb7"] {
            let path = dir.path().join(name);
            std::fs::copy(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures")
                    .join(name),
                &path,
            )
            .unwrap();
            let summary = load(&entry(&path), &AtomicBool::new(false)).unwrap();
            assert!(
                matches!(summary.value(Field::Pages), Some(Value::Number(1..))),
                "{name}"
            );
        }
    }

    #[test]
    fn notebook_hints_do_not_confuse_cells_with_handwritten_pages() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("notebook.ipynb");
        std::fs::write(&path, "{}").unwrap();
        let mut notebook = entry(&path);
        assert!(supported(&notebook));
        assert_eq!(sorting::family(&notebook), Category::Notebook);
        notebook.path.set_extension("xopp");
        assert!(supported(&notebook));
        assert_eq!(sorting::family(&notebook), Category::Handwriting);
    }

    #[test]
    fn vcv_patch_headers_read_modules_cables_and_rows_across_formats() {
        use std::io::Write;

        let directory = tempfile::tempdir().unwrap();
        let json_bytes = serde_json::to_vec(&serde_json::json!({
            "version": "2.6.0",
            "modules": [
                { "id": 1, "plugin": "Fundamental", "model": "VCO", "pos": [0, 0] },
                { "id": 2, "plugin": "Fundamental", "model": "VCF", "pos": [10, 0] },
                { "id": 3, "plugin": "Fundamental", "model": "VCA-1", "pos": [0, 1] },
                { "id": 4, "plugin": "Core", "model": "AudioInterface2", "pos": [8, 2] },
            ],
            "cables": [
                { "id": 1, "outputModuleId": 1, "outputId": 0, "inputModuleId": 2, "inputId": 0 },
                { "id": 2, "outputModuleId": 2, "outputId": 0, "inputModuleId": 3, "inputId": 0 },
                { "id": 3, "outputModuleId": 3, "outputId": 0, "inputModuleId": 4, "inputId": 0 },
            ]
        }))
        .unwrap();

        let raw_path = directory.path().join("raw.vcv");
        std::fs::write(&raw_path, &json_bytes).unwrap();

        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            let mut header = tar::Header::new_gnu();
            header.set_path("patch.json").unwrap();
            header.set_size(json_bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append(&header, json_bytes.as_slice()).unwrap();
            builder.finish().unwrap();
        }
        let mut encoder = zstd::stream::Encoder::new(Vec::new(), 3).unwrap();
        encoder.write_all(&tar_bytes).unwrap();
        let archive_bytes = encoder.finish().unwrap();

        let archive_path = directory.path().join("archive.vcv");
        std::fs::write(&archive_path, &archive_bytes).unwrap();

        for path in [&raw_path, &archive_path] {
            let file = entry(path);
            assert!(supported(&file));
            assert_eq!(sorting::family(&file), Category::VcvRack);
            let summary = load(&file, &AtomicBool::new(false)).unwrap();
            assert_eq!(summary.value(Field::Modules), Some(&Value::Number(4)));
            assert_eq!(summary.value(Field::Cables), Some(&Value::Number(3)));
            assert_eq!(summary.value(Field::Rows), Some(&Value::Number(3)));
            assert!(load(&file, &AtomicBool::new(true)).is_err());
        }

        let strip_path = directory.path().join("chain.vcvss");
        std::fs::write(
            &strip_path,
            serde_json::to_vec(&serde_json::json!({
                "stripVersion": 1,
                "leftModules": [
                    { "id": 1, "plugin": "Fundamental", "model": "VCO" }
                ],
                "leftWidth": 150.0,
                "rightModules": [
                    { "id": 2, "plugin": "Fundamental", "model": "VCF" },
                    { "id": 3, "plugin": "Fundamental", "model": "VCA-1" }
                ],
                "rightWidth": 240.0,
                "cables": [
                    { "outputModuleId": 1, "outputId": 0, "inputModuleId": 2, "inputId": 0 }
                ],
                "version": "2.6.0"
            }))
            .unwrap(),
        )
        .unwrap();
        let strip_file = entry(&strip_path);
        assert!(supported(&strip_file));
        assert_eq!(sorting::family(&strip_file), Category::VcvRack);
        let strip_summary = load(&strip_file, &AtomicBool::new(false)).unwrap();
        assert_eq!(strip_summary.value(Field::Modules), Some(&Value::Number(3)));
        assert_eq!(strip_summary.value(Field::Cables), Some(&Value::Number(1)));
        assert_eq!(strip_summary.value(Field::Rows), Some(&Value::Number(0)));
        assert!(load(&strip_file, &AtomicBool::new(true)).is_err());
    }
}
