//! Passive model records. A header never implies a complete shape count.
use super::*;

pub(super) fn read(mut input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    out.text(Field::MediaFormat, input.ext.to_ascii_uppercase());
    let properties_requested = input.wants(Field::CAD_PROPERTIES);
    headers(&mut input, out)?;
    if properties_requested
        && let Some(measured) =
            model3d::mass_properties(&input.entry.path, input.file, input.cancel)
    {
        measurements(measured, matches!(input.ext, "brep" | "brp"), out);
    }
    Ok(())
}

fn headers(input: &mut Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.ext {
        "step" | "stp" | "p21" | "stpz" | "ifc" | "ifczip" => {
            let size = input.file.metadata().map_err(|e| e.to_string())?.len();
            let limit = if size > 16 << 20 { 128 << 10 } else { 16 << 20 };
            let info = model3d::part21(&prefix(input.file, limit)?, input.ext, input.cancel)?;
            properties(info.header.properties, out);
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
        "fcstd" => freecad(inspection::freecad_inventory(input.file)?, out),
        "dwf" | "dwfx" | "sat" | "sab" | "iam" | "ipt" | "idw" | "rfa" | "rvt" | "par" | "asm"
        | "psm" | "dft" | "sldasm" | "slddrw" | "sldprt" => {
            let bytes = snapshot(input.file, 16 << 20)?;
            properties(
                model3d::saved::properties(&input.entry.path, &bytes, input.cancel)?,
                out,
            );
        }
        _ => (),
    }
    Ok(())
}

fn measurements(data: model3d::MassProperties, brep: bool, out: &mut Summary) {
    for (field, count) in [
        (Field::Solids, data.solids),
        (Field::Faces, data.faces),
        (Field::Edges, data.edges),
    ] {
        // Existing STEP columns count saved definitions and must not change when
        // enabling an unrelated measurement on a repeated assembly.
        if out.value(field).is_none()
            && let Some(n) = count
        {
            out.number(field, n)
        }
    }
    let unit = if brep { "u" } else { "mm" };
    for (field, n, power) in [
        (Field::SurfaceArea, data.area, "²"),
        (Field::SolidVolume, data.volume, "³"),
    ] {
        if let Some(n) = n {
            out.measurement(field, n, format!("{n:.4} {unit}{power}"))
        }
    }
    for (keys, values) in [
        ([Field::ExtentX, Field::ExtentY, Field::ExtentZ], data.spans),
        (
            [Field::CentroidX, Field::CentroidY, Field::CentroidZ],
            data.centroid,
        ),
    ] {
        if let Some(values) = values {
            for (field, n) in keys.into_iter().zip(values) {
                out.measurement(field, n, format!("{n:.4} {unit}"))
            }
        }
    }
    if let Some(values) = data.moments {
        for (field, n) in [Field::Inertia1, Field::Inertia2, Field::Inertia3]
            .into_iter()
            .zip(values)
        {
            // Length to the fifth can exceed fixed-point range. Non-negative finite
            // IEEE-754 values have the same order as their unsigned bit patterns.
            out.amount(field, n.abs().to_bits(), format!("{n:.4e} {unit}⁵"))
        }
    }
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

fn properties(values: Vec<(String, String)>, out: &mut Summary) {
    for (key, value) in values {
        let field = match key.as_str() {
            "Title" => Field::Project,
            "Author" => Field::Author,
            "Timestamp" => {
                out.recorded(Field::Authored, &value);
                continue;
            }
            "Schema" => Field::CadSchema,
            "Preprocessor" | "Originating system" | "Product" | "Created with" | "Application" => {
                Field::CadSystem
            }
            "DWF version" | "File version" | "Revit version" | "Inventor release" => Field::Version,
            "Part number" => Field::PartNumber,
            "Revision" => Field::Revision,
            _ => {
                saved_count(&key, &value, out);
                continue;
            }
        };
        out.text(field, value);
    }
}

fn saved_count(key: &str, value: &str, out: &mut Summary) {
    let field = match key {
        "Components" => Field::Components,
        "Sheets" | "Fixed pages" => Field::Sheets,
        "Models" => Field::Models,
        "Bodies" => Field::Bodies,
        "Faces" => Field::Faces,
        "Edges" => Field::Edges,
        "Records" => Field::Entities,
        _ => return,
    };
    if let Ok(n) = value.parse::<u64>() {
        out.number(field, n)
    }
}

fn freecad(info: inspection::FreeCadInventory, out: &mut Summary) {
    out.text(Field::CadSystem, "FreeCAD");
    out.text(Field::Project, info.title);
    out.text(Field::Version, info.version);
    out.text(Field::Author, info.author);
    out.recorded(Field::Authored, &info.date);
    out.number(Field::Shapes, info.features);
    out.number(Field::Bodies, info.bodies);
    out.number(Field::Components, info.links);
    out.number(Field::Sheets, info.sheets);
    out.number(Field::Threaded, info.threaded);
    out.text(Field::FirstMaterial, info.material);
    for (field, value) in [
        (Field::MaterialDensity, info.density_g_cm3),
        (Field::MassG, info.mass_g),
        (Field::FinishRa, info.roughness_um),
    ] {
        if let Some(n) = value {
            out.measurement(
                field,
                n,
                format!("{n:.5}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string(),
            );
        }
    }
}
