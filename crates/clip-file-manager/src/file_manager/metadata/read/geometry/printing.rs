//! Compare the material settings stored by the slicer. No machine commands run.
use super::*;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if matches!(input.ext, "gco" | "gcode") {
        let job = gcode::inventory(input.file)?;
        settings(job, out);
    } else {
        let resin = inspection::resin_inventory(input.file, input.ext)?;
        out.dimensions(resin.width, resin.height);
        for (field, n) in [
            (Field::Exposure, resin.exposure),
            (Field::BottomExposure, resin.bottom),
        ] {
            if n > 0. {
                out.measurement(field, n.into(), format!("{n} s"))
            }
        }
        out.number(Field::BottomLayers, resin.bottom_count);
        if let Some(m) = resin.settings {
            for (field, n, units) in [
                (Field::LiftSpeed, m.lift_mm_min, "mm/min"),
                (Field::RetractSpeed, m.retract_mm_min, "mm/min"),
                (Field::MaterialVolume, m.volume_ml, "cm³"),
                (Field::MassG, m.grams, "g"),
            ] {
                if n > 0. {
                    out.measurement(field, n.into(), format!("{n} {units}"))
                }
            }
        }
        timing(
            Some(resin.layers),
            Some(resin.height_mm),
            Some(resin.seconds.into()),
            out,
        );
    }
    Ok(())
}

pub(super) fn settings(job: gcode::SlicerJob, out: &mut Summary) {
    out.text(Field::Slicer, job.slicer);
    out.text(Field::Printer, job.printer);
    out.text(Field::Filament, job.material);
    out.text(Field::FilamentColors, job.colors);
    if let Some(n) = job.slots {
        out.number(Field::Spools, n)
    }
    for (key, value, unit) in [
        (Field::FilamentLength, job.length_m, "m"),
        (Field::MaterialVolume, job.volume_ml, "cm³"),
        (Field::MassG, job.grams, "g"),
        (Field::Infill, job.infill, "%"),
        (Field::NozzleC, job.nozzle_c, "°C"),
        (Field::BedC, job.bed_c, "°C"),
        (Field::SpanX, job.bounds[0], "mm"),
        (Field::SpanY, job.bounds[1], "mm"),
        (Field::SpanZ, job.bounds[2], "mm"),
    ] {
        if let Some(x) = value {
            let estimate = if key == Field::MaterialVolume && job.volume_estimated {
                "≈"
            } else {
                ""
            };
            out.measurement(
                key,
                x,
                format!(
                    "{estimate}{} {unit}",
                    format!("{x:.4}")
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                ),
            )
        }
    }
    timing(job.layers, job.height_mm, job.seconds, out)
}
fn timing(layers: Option<u32>, height: Option<f32>, seconds: Option<u64>, out: &mut Summary) {
    if let Some(n) = layers {
        out.number(Field::Layers, n)
    }
    if let Some(h) = height {
        out.measurement(Field::LayerHeight, h.into(), format!("{h} mm"))
    }
    if let Some(s) = seconds.filter(|s| *s > 0) {
        out.amount(
            Field::PrintTime,
            s,
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
        );
    }
}
