use super::*;

pub(super) fn artwork(
    path: &Path,
    data: &[u8],
    out: &mut Inventory,
    cancel: &AtomicBool,
) -> Result {
    match out.format {
        "Gerber Job" => {
            let job = kicad::GerberJobDocument::parse(path, data, cancel)?;
            out.title = job.project_name;
            out.version = job.revision;
            out.copper = job.layer_count.and_then(|n| n.try_into().ok());
            out.size = job.board_size_mm;
            out.thickness = job.board_thickness_mm;
            if job.finish != "Unspecified" {
                out.finish = job.finish
            }
            let minimum = |name: &str| {
                job.design_rules
                    .iter()
                    .flat_map(|r| r.rules.iter())
                    .filter(|(key, _)| key == name)
                    .filter_map(|(_, value)| value.parse::<f64>().ok())
                    .filter(|n| n.is_finite() && *n >= 0.)
                    .min_by(f64::total_cmp)
            };
            out.width_rule_mm = minimum("MinLineWidth");
            out.clearance_mm = minimum("LineToLine");
            out.files = Some(job.files.len());
        }
        "Pick & Place" => {
            let job = crate::eda::pick_place::PickAndPlaceDocument::parse(data, cancel)?;
            out.components = Some(job.placements.len());
            out.footprints = Some(job.unique_packages);
            out.units = job.units;
        }
        "HPGL Plot" => crate::eda::hpgl::metrics(data, out, cancel)?,
        "GenCAD" => gencad(&String::from_utf8_lossy(data), out),
        "Specctra DSN" => {
            crate::eda::interchange::routing_metrics(&String::from_utf8_lossy(data), out)?
        }
        _ => {}
    }
    Ok(())
}

fn gencad(text: &str, out: &mut Inventory) {
    let mut section = "";
    for line in text.lines().map(str::trim) {
        let mut words = line.split_ascii_whitespace();
        let Some(first) = words.next() else { continue };
        if first.starts_with('$') {
            section = first;
            continue;
        }
        match (section, first) {
            ("$HEADER", "UNITS") => out.units = words.next().unwrap_or_default().into(),
            ("$COMPONENTS", "COMPONENT") => *out.components.get_or_insert(0) += 1,
            ("$SIGNALS", "SIGNAL") => *out.nets.get_or_insert(0) += 1,
            ("$ROUTES", "VIA") => *out.vias.get_or_insert(0) += 1,
            ("$SHAPES", "SHAPE") => *out.footprints.get_or_insert(0) += 1,
            _ => {}
        }
    }
}

pub(super) fn circuit(
    path: &Path,
    data: &[u8],
    out: &mut Inventory,
    cancel: &AtomicBool,
) -> Result {
    match out.format {
        "SPICE Netlist" => {
            // The ordinary netlist reader uses NoIncludeLoader. It never
            // resolves .include references, evaluates expressions or simulates.
            let doc = spice::SpiceNetlistDocument::parse(path, data, cancel)?;
            out.title = doc.title;
            out.analysis = doc.analyses.join(", ");
            out.components = Some(doc.component_count);
            out.nodes = Some(doc.node_count);
            out.models = Some(doc.models.len());
            out.subcircuits = Some(doc.subcircuits.len());
            out.parameterized = Some(doc.has_parameters);
        }
        "LTspice Plot Settings" => {
            let plot = spice::LtspicePlotDocument::parse(data, cancel)?;
            out.traces = Some(plot.trace_count);
            out.analysis = plot
                .sections
                .into_iter()
                .map(|s| s.analysis)
                .collect::<Vec<_>>()
                .join(", ");
        }
        "Micro-Cap" => {
            let text = String::from_utf8_lossy(data);
            let main = text.split("\n[Schematic]").next().unwrap_or_default();
            out.components = Some(main.matches("\n[Comp]").count());
            out.wires = Some(main.matches("\n[Wire]").count());
        }
        "Keysight ADS netlist" => {
            crate::eda::simulation::ads_metrics(&String::from_utf8_lossy(data), out)
        }
        _ => {}
    }
    Ok(())
}
