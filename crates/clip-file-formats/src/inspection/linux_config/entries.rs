use super::*;

fn section(line: &str) -> Option<&str> {
    let name = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    (!name.is_empty() && name.len() <= 256).then_some(name)
}

pub(super) fn identify(ext: &str, text: &str) -> Option<Format> {
    let mut unit = false;
    for name in text.lines().filter_map(section) {
        match (ext, name) {
            ("desktop", "Desktop Entry") => return Some(Format::Desktop),
            ("service", "D-BUS Service") => return Some(Format::Bus),
            ("target", "Unit" | "Install") => return Some(Format::Unit),
            // Shutdown and similar action-only services can contain just [Unit].
            ("service", "Unit" | "Service")
            | ("timer", "Timer")
            | ("socket", "Socket")
            | ("mount", "Mount")
            | ("path", "Path") => unit = true,
            _ => (),
        }
    }
    unit.then_some(Format::Unit)
}

struct Field<'a> {
    section: &'a str,
    section_id: usize,
    key: &'a str,
    value: &'a str,
}

fn fields<'a>(lines: &'a [String], unparsed: &mut Vec<String>) -> Vec<Field<'a>> {
    let mut group = "";
    let mut section_id = 0;
    let mut fields = Vec::new();
    for line in lines {
        if let Some(name) = section(line) {
            group = name;
            section_id += 1;
        } else if let Some((key, value)) = line.split_once('=')
            && !group.is_empty()
            && !key.trim().is_empty()
        {
            fields.push(Field {
                section: group,
                section_id,
                key: key.trim(),
                value: value.trim(),
            });
        } else {
            unparsed.push(line.clone());
        }
    }
    fields
}

fn highlights(format: Format, ext: &str) -> (&'static str, &'static str) {
    match format {
        Format::Desktop => (
            "Desktop entry",
            "Type Exec URL Icon Actions Categories MimeType",
        ),
        Format::Bus => (
            "D-Bus service",
            "Exec SystemdService User AssumedAppArmorLabel",
        ),
        _ => match ext {
            "service" => (
                "systemd service",
                "ExecStart Type EnvironmentFile User Restart WorkingDirectory SuccessAction",
            ),
            "timer" => (
                "systemd timer",
                "OnCalendar OnBootSec OnStartupSec OnUnitActiveSec OnUnitInactiveSec OnActiveSec Unit Persistent",
            ),
            "socket" => (
                "systemd socket",
                "ListenStream ListenDatagram ListenSequentialPacket ListenFIFO ListenNetlink Service SocketMode",
            ),
            "mount" => ("systemd mount", "What Where Type Options"),
            "path" => (
                "systemd path",
                "PathExists PathExistsGlob PathChanged PathModified DirectoryNotEmpty Unit",
            ),
            _ => (
                "systemd target",
                "Requires Wants After Before Conflicts WantedBy",
            ),
        },
    }
}

// Long association lists remain complete in the detail and comparison fields.
fn preview(value: &str) -> &str {
    &value[..value.floor_char_boundary(200)]
}

fn relation(f: &Field<'_>) -> Option<&'static str> {
    match (f.section, f.key) {
        ("Unit", "After" | "Before") => Some("Ordering"),
        ("Unit", "Requires" | "Wants" | "Requisite" | "BindsTo" | "Upholds") => Some("Dependency"),
        (
            "Unit",
            "PartOf"
            | "Conflicts"
            | "OnFailure"
            | "OnSuccess"
            | "PropagatesReloadTo"
            | "ReloadPropagatedFrom"
            | "PropagatesStopTo"
            | "StopPropagatedFrom"
            | "JoinsNamespaceOf",
        ) => Some("Relationship"),
        ("Install", "WantedBy" | "RequiredBy" | "UpheldBy" | "Also" | "Alias") => {
            Some("Installation")
        }
        ("Path" | "Timer", "Unit")
        | ("Socket", "Service")
        | ("D-BUS Service", "SystemdService") => Some("Activation"),
        _ => None,
    }
}

fn overview(
    diagram: &mut Diagram,
    fields: &[Field<'_>],
    format: Format,
    ext: &str,
) -> Result<String> {
    let (title, keys) = highlights(format, ext);
    let selector = match format {
        Format::Desktop => ("Desktop Entry", "Name"),
        Format::Bus => ("D-BUS Service", "Name"),
        _ => ("Unit", "Description"),
    };
    let description = fields
        .iter()
        .find(|f| (f.section, f.key) == selector)
        .map_or(title, |f| f.value);
    let summary = format!(
        "{} · {} directives",
        &description[..description.floor_char_boundary(140)],
        fields.len()
    );
    diagram.sheet("Overview")?;
    let root = diagram.node(
        title,
        preview(description),
        "Only saved declarations are shown. Referenced files and commands stay inactive.",
        None,
        Some([0., 0.]),
    )?;
    let mut selected = Vec::new();
    for key in keys.split_ascii_whitespace() {
        let hit = fields
            .iter()
            .find(|f| f.key == key && !f.section.starts_with("Desktop Action "));
        if let Some(f) = hit {
            selected.push(f);
        }
    }
    if selected.is_empty() {
        selected.extend(fields.iter().filter(|f| f.key != selector.1).take(4));
    }
    let n = selected.len().min(4);
    for (i, f) in selected.into_iter().take(n).enumerate() {
        let y = (i as f32 - (n as f32 - 1.) * 0.5) * 38.;
        let key = diagram.node(
            f.key,
            preview(f.value),
            &format!("[{}]\n{}={}", f.section, f.key, f.value),
            Some(root),
            Some([190., y]),
        )?;
        let value = if f.value.is_empty() {
            "(empty)"
        } else {
            f.value
        };
        let label = &value[..value.floor_char_boundary(120)];
        diagram.node(label, "Saved value", value, Some(key), Some([380., y]))?;
    }
    Ok(summary)
}

fn links(diagram: &mut Diagram, fields: &[Field<'_>], token: &AtomicBool) -> Result<()> {
    let mut root = None;
    let mut y = 0.;
    for f in fields {
        let Some(kind) = relation(f) else { continue };
        check(token)?;
        if root.is_none() {
            diagram.sheet("Declared links")?;
            root = Some(diagram.node(
                "This unit",
                "Explicit relationships",
                "Ordering and activation are separate relationships.",
                None,
                Some([0., 0.]),
            )?);
        }
        let key = diagram.node(f.key, kind, f.value, root, Some([190., y]))?;
        for other in f.value.split_ascii_whitespace() {
            diagram.node(
                other,
                kind,
                &format!("[{}] {}", f.section, f.key),
                Some(key),
                Some([380., y]),
            )?;
            y += 38.;
        }
        y += 38.;
    }
    Ok(())
}

fn declarations(diagram: &mut Diagram, fields: &[Field<'_>], token: &AtomicBool) -> Result<()> {
    for section in fields.chunk_by(|a, b| a.section_id == b.section_id) {
        let group = section[0].section;
        for (page, part) in section.chunks(12).enumerate() {
            check(token)?;
            let title = if section.len() > 12 {
                format!("{group} · {}", page + 1)
            } else {
                group.to_owned()
            };
            diagram.sheet(&title)?;
            let parent = diagram.node(
                group,
                "Section",
                "Saved directives in file order",
                None,
                Some([0., 0.]),
            )?;
            for (index, f) in part.iter().enumerate() {
                let y = (index as f32 - (part.len() as f32 - 1.) * 0.5) * 38.;
                let detail = format!("[{}]\n{}={}", f.section, f.key, f.value);
                diagram.node(
                    f.key,
                    preview(f.value),
                    &detail,
                    Some(parent),
                    Some([190., y]),
                )?;
            }
        }
    }
    Ok(())
}

pub(super) fn render(
    source: &mut Source,
    format: Format,
    ext: &str,
    token: &AtomicBool,
) -> Result<(Diagram, String)> {
    let fields = fields(&source.statements, &mut source.unknown);
    if fields.is_empty() {
        return Err("No configuration fields".into());
    }
    let mut diagram = Diagram::new(highlights(format, ext).0);
    let summary = overview(&mut diagram, &fields, format, ext)?;
    if matches!(format, Format::Unit | Format::Bus) {
        links(&mut diagram, &fields, token)?;
    }
    declarations(&mut diagram, &fields, token)?;
    Ok((diagram, summary))
}
