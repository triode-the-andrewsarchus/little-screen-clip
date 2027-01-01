use super::*;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let h = little_clip_core::eda::inventory(&input.entry.path, input.file, input.cancel)?;
    out.text(Field::MediaFormat, h.format);
    out.text(Field::Title, h.title);
    out.text(Field::Version, h.version);
    for (field, value) in [
        (Field::Components, h.components),
        (Field::Nets, h.nets),
        (Field::Vias, h.vias),
        (Field::Copper, h.copper),
        (Field::Layers, h.layers),
        (Field::Wires, h.wires),
        (Field::Sheets, h.sheets),
        (Field::Footprints, h.footprints),
        (Field::Symbols, h.symbols),
        (Field::Pins, h.pins),
        (Field::PadCount, h.pads),
        (Field::Boards, h.boards),
        (Field::NetClasses, h.classes),
        (Field::PackageCount, h.files),
    ] {
        if let Some(n) = value {
            out.number(field, n)
        }
    }
    for (field, value) in [
        (Field::BoardWidth, h.size.map(|s| s[0])),
        (Field::BoardHeight, h.size.map(|s| s[1])),
        (Field::Thickness, h.thickness),
    ] {
        if let Some(mm) = value.filter(|v| *v > 0.) {
            out.measurement(field, mm, format!("{mm:.2} mm"));
        }
    }
    Ok(())
}
