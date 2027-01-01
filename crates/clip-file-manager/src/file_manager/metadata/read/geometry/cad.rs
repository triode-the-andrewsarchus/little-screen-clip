//! Passive model records. A header never implies a complete shape count.
use super::*;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    out.text(Field::MediaFormat, input.ext.to_ascii_uppercase());
    match input.ext {
        "step" | "stp" | "p21" | "stpz" | "ifc" | "ifczip" => {
            let size = input.file.metadata().map_err(|e| e.to_string())?.len();
            let limit = if size > 16 << 20 { 128 << 10 } else { 16 << 20 };
            let info = model3d::part21(&prefix(input.file, limit)?, input.ext, input.cancel)?;
            for (label, value) in info.header.properties {
                match label.as_str() {
                    "Author" => out.text(Field::Author, value),
                    "Timestamp" => out.recorded(Field::Authored, &value),
                    "Schema" => out.text(Field::CadSchema, value),
                    "Preprocessor" | "Originating system" => out.text(Field::CadSystem, value),
                    _ => (),
                }
            }
            if let Some(t) = info.topology {
                topology(t, out)
            }
        }
        "dxf" => {
            let drawing = model3d::dxf_inventory(&snapshot(input.file, 16 << 20)?, input.cancel)?;
            out.number(Field::Sheets, drawing.sheets);
            out.number(Field::Layers, drawing.layers);
            out.text(Field::Version, drawing.version);
            out.text(Field::Units, drawing.units.unwrap_or_default());
        }
        "scad" => {
            let bytes = snapshot(input.file, 1 << 20)?;
            let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
            let script = model3d::scad::Script::parse(text)?;
            out.number(Field::Parameters, script.parameters.len());
            out.text(Field::CadSystem, "OpenSCAD");
        }
        _ => (),
    }
    Ok(())
}

fn topology(t: model3d::Topology, out: &mut Summary) {
    out.text(Field::Units, t.units);
    out.text(Field::FirstMaterial, t.material);
    out.number(Field::Entities, t.entities);
    out.number(Field::Solids, t.solids);
    out.number(Field::Faces, t.faces);
    out.number(Field::Edges, t.edges);
    if let Some(b) = t.building {
        out.text(Field::Project, b.project);
        out.number(Field::Storeys, b.storeys);
        out.number(Field::Spaces, b.spaces);
        out.number(Field::Walls, b.walls);
        out.number(Field::Doors, b.doors);
        out.number(Field::Windows, b.windows);
        out.number(Field::Slabs, b.slabs);
        out.number(Field::Fasteners, b.fasteners);
        if let Some([lat, lon]) = b.site {
            out.measurement(Field::Latitude, lat, format!("{lat:.5}°"));
            out.measurement(Field::Longitude, lon, format!("{lon:.5}°"));
        }
    } else {
        out.number(Field::Components, t.components);
        out.number(Field::Datums, t.datums);
        if let Some(depth) = t.depth {
            out.number(Field::StructDepth, depth)
        }
    }
}
