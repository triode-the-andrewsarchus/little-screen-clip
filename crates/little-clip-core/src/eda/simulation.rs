//! Self-contained Micro-Cap sheets and Keysight ADS text exports.
//! Simulator commands, equations and file references remain inert text.
mod microcap;

use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use std::{path::Path, sync::atomic::AtomicBool};

const CANCELLED: &str = "Simulation preview cancelled";
const MICROCAP: &str = "Micro-Cap";
const ADS: &str = "Keysight ADS netlist";

/// These formats share suffixes with generic SPICE decks, logs and source files.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "cir" | "net" | "ckt" | "ads" | "log") {
        return None;
    }
    if ext == "log"
        && !path
            .file_name()?
            .to_str()?
            .eq_ignore_ascii_case("netlist.log")
    {
        return None;
    }
    let head = &prefix[..prefix.len().min(8192)];
    let text = String::from_utf8_lossy(head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head));
    let text = text.trim_start();
    if ext == "cir" && text.lines().next() == Some("[Main]") {
        let main = text.split("\n[").next()?.trim_end();
        return (main.lines().any(|l| l == "FileType=CIR")
            && main.lines().any(|l| l == "Program=Micro-Cap"))
        .then_some(MICROCAP);
    }
    ads_header(text).then_some(ADS)
}

fn ads_header(text: &str) -> bool {
    if text.starts_with("; Translated with ADS Netlist Translator ") {
        return true;
    }
    let options = text
        .lines()
        .take(80)
        .map(str::trim_start)
        .find(|s| !s.is_empty() && !s.starts_with(';'));
    options.is_some_and(|line| {
        line.starts_with("Options ")
            && line.contains("UseNutmegFormat=")
            && line.contains("TopDesignName=\"")
    })
}

pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, CANCELLED)?;
    if bytes.len() > MAX_BYTES || bytes.contains(&0) {
        return Err("Expected a bounded text circuit".into());
    }
    let format = detect(path, bytes).ok_or("Unrecognized simulation format")?;
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut out = Drawing::new(format, title, if format == ADS { "rows" } else { "px" });
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes));
    if format == ADS {
        ads(&mut out, &text, cancel)?;
    } else {
        microcap::read(&mut out, &text, cancel)?;
    }
    if out.is_empty() {
        return Err("No supported circuit objects".into());
    }
    Ok(out)
}

/// Exported ADS decks have no schematic coordinates. Keep instance names scoped
/// to their subnetwork, with net names and parameters in declaration order.
fn ads(out: &mut Drawing, text: &str, cancel: &AtomicBool) -> Result<(), String> {
    let mut scope = "";
    let mut rows = 0usize;
    let mut continuation = false;
    for (i, line) in text.lines().enumerate() {
        if i % 256 == 0 {
            check_cancelled(cancel, CANCELLED)?;
        }
        let line = line.trim();
        let skip = continuation;
        continuation = line.ends_with('\\');
        if skip || line.starts_with([';', '#']) {
            continue;
        }
        if let Some(name) = line.strip_prefix("define ") {
            scope = name
                .split([' ', '(', '\t'])
                .find(|s| !s.is_empty() && s.len() <= 96)
                .unwrap_or_default();
            continue;
        }
        if line.starts_with("end ") {
            scope = "";
            continue;
        }
        if let Some((key, value)) = ads_item(line, scope) {
            // Bound each column so a long list remains useful at fit-to-page zoom.
            let x = 60. * (rows / 40) as f64;
            let y = -((rows % 40) as f64);
            if rows.is_multiple_of(40) {
                out.line("Netlist", [x - 29., y + 0.65], [x + 29., y + 0.65], 0.);
            }
            out.label("Netlist", [x, y], &format!("{key}   {value}"));
            out.details.push((key, value));
            rows += 1;
            if rows >= 2048 {
                out.notes
                    .push("Showing the first 2048 instance and analysis records.".into());
                break;
            }
        }
    }
    out.notes.push("Generated index of devices and analysis settings. Entries show the first line of each declaration. No files loaded or equations evaluated.".into());
    Ok(())
}

pub(super) fn ads_metrics(text: &str, out: &mut super::Inventory) {
    let mut declarations = 0;
    let mut continuation = false;
    for line in text.lines().map(str::trim) {
        let skip = continuation;
        continuation = line.ends_with('\\');
        if !skip && !line.starts_with([';', '#']) && ads_item(line, "").is_some() {
            declarations += 1;
        }
    }
    out.commands = Some(declarations);
}

fn ads_item(line: &str, scope: &str) -> Option<(String, String)> {
    let (kind, rest) = line.split_once(':')?;
    if kind.len() > 96 || kind.contains(['=', ' ', '\t']) {
        return None;
    }
    let rest = rest.trim_start();
    let id = rest.split_ascii_whitespace().next()?;
    if id.len() > 96 || id.contains('=') {
        return None;
    }
    let kind = kind.trim_matches('"');
    let key = if scope.is_empty() {
        format!("{kind}:{id}")
    } else {
        format!("{scope}/{kind}:{id}")
    };
    let value = rest[id.len()..]
        .trim_end_matches('\\')
        .trim()
        .chars()
        .take(256)
        .collect();
    Some((key, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_suffixes_are_conservative() {
        assert_eq!(
            detect(Path::new("x.cir"), b"* Micro-Cap\nR1 N1 0 10k\n.end"),
            None
        );
        assert_eq!(
            detect(
                Path::new("x.cir"),
                b"[Main]\nFileType=CIR\n[Other]\nProgram=Micro-Cap"
            ),
            None
        );
        assert_eq!(
            detect(Path::new("x.ads"), b"<ADSWorkspace Revision=\"1\"/>"),
            None
        );
        assert_eq!(
            detect(Path::new("x.net"), b"define X (a b)\nR:R1 a b R=10"),
            None
        );
    }

    #[test]
    fn ads_subnet_parameters_are_inert() {
        let bytes = br#"Options UseNutmegFormat=no TopDesignName="test:filter:schematic"
define LC ( A B )
L:L1 A B L=4 nH
end LC
#uselib "ckt", "P_Probe"
LC:X1 net1 net2
"#;
        let out = read(Path::new("netlist.log"), bytes, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.units, "rows");
        assert_eq!(
            out.details,
            [
                ("LC/L:L1".into(), "A B L=4 nH".into()),
                ("LC:X1".into(), "net1 net2".into())
            ]
        );
    }

    #[test]
    fn recursive_symbol_is_rejected() {
        let input = br#"[Main]
FileType=CIR
Program=Micro-Cap
[shapedef]
Name=Loop
Root="Loop",0,0,0
[Circuit]
[Comp]
Name=Loop
Px=0,0
"#;
        let err = read(Path::new("loop.cir"), input, &AtomicBool::new(false)).unwrap_err();
        assert!(err.contains("recursive"));
    }

    #[test]
    fn embedded_symbols_and_wire_coordinates() {
        for coords in [
            "Grid=1,2\nRot=5\n[Wire]\nGrids=1,2,5,2",
            "Px=8,16\nRot=5\n[Wire]\nPxs=8,16,40,16",
        ] {
            let input = format!(
                "[Main]\r\nFileType=CIR\r\nProgram=Micro-Cap\r\n[shapedef]\nName=Lead\nLine=0,0,8,0\n[compdef]\nName=R\nShape=Lead\n[Circuit]\n[Comp]\nName=R\n{coords}\n[Schematic]"
            );
            let out = read(
                Path::new("x.cir"),
                input.as_bytes(),
                &AtomicBool::new(false),
            )
            .unwrap()
            .finish(input.as_bytes())
            .unwrap();
            assert_eq!(out.bounds, [8., 8., 40., 16.]);
        }
    }
}
