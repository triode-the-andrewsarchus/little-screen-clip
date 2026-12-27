//! These lists describe registrations. A row doesn't imply a visible device
//! node, an attached disk or an active filesystem mount.
use super::{Fact, Value, invalid};
use crate::system::model::Registration;
use std::io;

pub(in crate::system) const DEVICES: &str = "/proc/devices";
pub(in crate::system) const FILESYSTEMS: &str = "/proc/filesystems";

impl Registration {
    pub(in crate::system) fn group(self) -> &'static str {
        match self {
            Self::Character(_) => "Character devices",
            Self::Block(_) => "Block devices",
            Self::Filesystem { nodev: true } => "No block device",
            Self::Filesystem { nodev: false } => "Device-backed",
        }
    }

    pub(in crate::system) fn major(self) -> Option<u32> {
        match self {
            Self::Character(n) | Self::Block(n) => Some(n),
            Self::Filesystem { .. } => None,
        }
    }
}

fn device(line: &str, block: Option<bool>) -> io::Result<(&str, Registration)> {
    let (number, name) = line.split_once(char::is_whitespace).ok_or_else(invalid)?;
    let major: u32 = number.parse().map_err(|_| invalid())?;
    let kind = match block.ok_or_else(invalid)? {
        true => Registration::Block(major),
        false => Registration::Character(major),
    };
    Ok((name.trim(), kind))
}

fn filesystem(line: &str) -> io::Result<(&str, Registration)> {
    let mut fields = line.split_whitespace();
    let first = fields.next().ok_or_else(invalid)?;
    let nodev = first == "nodev";
    let name = if nodev {
        fields.next().ok_or_else(invalid)?
    } else {
        first
    };
    if fields.next().is_some() {
        return Err(invalid());
    }
    Ok((name, Registration::Filesystem { nodev }))
}

pub(super) fn decode(path: &str, text: &str) -> io::Result<Vec<Fact>> {
    let mut facts = Vec::new();
    let mut block = None;
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let (name, kind) = match (path, line) {
            (FILESYSTEMS, _) => filesystem(line)?,
            (DEVICES, "Character devices:") => {
                block = Some(false);
                continue;
            }
            (DEVICES, "Block devices:") => {
                block = Some(true);
                continue;
            }
            (DEVICES, _) => device(line, block)?,
            _ => return Err(invalid()),
        };
        if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
            return Err(invalid());
        }
        if facts.len() == 512 {
            facts.push(Fact::failure(
                "Registration coverage",
                path.into(),
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "First 512 registrations shown",
                ),
            ));
            break;
        }
        let (key, value, origin) = match kind.major() {
            Some(major) => (
                format!("Major {major} · {name}"),
                kind.group().to_owned(),
                "procfs devices",
            ),
            None => (
                format!("Filesystem · {name}"),
                match kind {
                    Registration::Filesystem { nodev: true } => "nodev · no block device required",
                    _ => "Block device required",
                }
                .to_owned(),
                "procfs filesystems",
            ),
        };
        let mut field = Fact::text(key, value, path.into());
        field.origin = origin.into();
        field.raw = Some(line.into());
        field.semantic = Some(Value::Registration {
            kind,
            name: name.into(),
        });
        facts.push(field);
    }
    if facts.is_empty() {
        return Err(invalid());
    }
    Ok(facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn major_number_spaces_are_independent_and_registrations_can_share_numbers() {
        let rows = decode(
            DEVICES,
            "Character devices:\n  1 mem\n  1 another\n\nBlock devices:\n  1 ramdisk\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].display_value(), "Character devices");
        assert_eq!(rows[2].display_value(), "Block devices");
        assert!(decode(DEVICES, "1 mem").is_err());
        assert!(decode(DEVICES, "Block devices:\n-1 disk").is_err());
    }

    #[test]
    fn filesystem_flags_describe_registration_without_inferring_mounts() {
        let rows = decode(FILESYSTEMS, "nodev\tsysfs\n\text4\n").unwrap();
        assert_eq!(rows[0].display_value(), "nodev · no block device required");
        assert_eq!(rows[1].display_value(), "Block device required");
        assert!(decode(FILESYSTEMS, "nodev").is_err());
        assert!(decode(FILESYSTEMS, "nodev sysfs garbage").is_err());
    }
}
