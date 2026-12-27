//! Bounded process identity, scheduling, resource counts and session fields.
use serde::{Deserialize, Serialize};
use std::{io, io::Read, path::Path};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Stat {
    pub pid: u32,
    pub start: u64,
    pub name: String,
    pub parent: i32,
    pub group: i32,
    pub session: i32,
    pub tty: u32,
    pub foreground: i32,
    // Local display fields only. Keep the shared descriptor scan wire format small.
    #[serde(skip)]
    pub state: char,
    #[serde(skip)]
    pub threads: Option<u32>,
    #[serde(skip)]
    pub activity: Activity,
}

/// Optional fields after the process name can differ between kernel versions.
#[derive(Clone, Debug, Default)]
pub(super) struct Activity {
    pub user: Option<u64>,
    pub system: Option<u64>,
    pub virtual_bytes: Option<u64>,
    pub resident_pages: Option<u64>,
    pub minor_faults: Option<u64>,
    pub major_faults: Option<u64>,
    pub nice: Option<i32>,
    pub last_cpu: Option<u32>,
}
pub(super) fn read(path: &Path) -> io::Result<Stat> {
    let mut bytes = Vec::new();
    let pin = super::super::proc_reports::pin_proc(&path.join("stat"))?;
    super::super::collector::open_kernel_attribute(
        &pin,
        little_clip_core::kernel_interface::Filesystem::Proc,
    )?
    .take(4096)
    .read_to_end(&mut bytes)?;
    if bytes.len() == 4096 {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    parse(&bytes)
}
pub(super) fn parse(bytes: &[u8]) -> io::Result<Stat> {
    let malformed = || io::Error::new(io::ErrorKind::InvalidData, "Malformed process stat");
    let open = bytes
        .iter()
        .position(|b| *b == b'(')
        .ok_or_else(malformed)?;
    let close = bytes
        .iter()
        .rposition(|b| *b == b')')
        .filter(|i| *i > open)
        .ok_or_else(malformed)?;
    let pid = std::str::from_utf8(&bytes[..open])
        .map_err(|_| malformed())?
        .trim()
        .parse::<u32>()
        .map_err(|_| malformed())?;
    let tail = std::str::from_utf8(&bytes[close + 1..]).map_err(|_| malformed())?;
    let fields = tail.split_whitespace().take(37).collect::<Vec<_>>();
    if fields.len() < 20 || fields[0].len() != 1 {
        return Err(malformed());
    }
    let number = |i: usize| fields[i].parse::<i32>().map_err(|_| malformed());
    Ok(Stat {
        pid,
        state: char::from(fields[0].as_bytes()[0]),
        threads: fields[17].parse().ok(),
        // fields[0] is the state, field 3 in proc_pid_stat(5).
        activity: Activity {
            user: fields[11].parse().ok(),
            system: fields[12].parse().ok(),
            virtual_bytes: fields.get(20).and_then(|s| s.parse().ok()),
            resident_pages: fields.get(21).and_then(|s| s.parse().ok()),
            minor_faults: fields[7].parse().ok(),
            major_faults: fields[9].parse().ok(),
            nice: fields[16].parse().ok(),
            last_cpu: fields.get(36).and_then(|s| s.parse().ok()),
        },
        start: fields[19].parse().map_err(|_| malformed())?,
        name: String::from_utf8_lossy(&bytes[open + 1..close])
            .chars()
            .take(64)
            .collect(),
        parent: number(1)?,
        group: number(2)?,
        session: number(3)?,
        tty: number(4)? as u32,
        foreground: number(5)?,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn fixture(pid: u32, name: &str, start: u64) -> Vec<u8> {
        let mut fields = vec![
            "S".to_string(),
            "1".into(),
            "10".into(),
            "10".into(),
            "34817".into(),
            "10".into(),
        ];
        fields.extend(std::iter::repeat_n("0".to_string(), 13));
        fields.push(start.to_string());
        format!("{pid} ({name}) {}\n", fields.join(" ")).into_bytes()
    }
    #[test]
    fn scheduler_and_memory_fields_stay_aligned_after_a_tricky_comm() {
        let fields = (3..=39)
            .map(|n| match n {
                3 => "R".to_owned(),
                19 => "-6".to_owned(),
                n => n.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        let stat = parse(format!("106 (test ) (name) {fields}").as_bytes()).unwrap();
        assert_eq!(stat.start, 22);
        assert_eq!(stat.threads, Some(20));
        assert_eq!(stat.activity.user, Some(14));
        assert_eq!(stat.activity.system, Some(15));
        assert_eq!(stat.activity.resident_pages, Some(24));
        assert_eq!(stat.activity.virtual_bytes, Some(23));
        assert_eq!(stat.activity.nice, Some(-6));
        assert_eq!(stat.activity.last_cpu, Some(39));
        assert_eq!(stat.activity.minor_faults, Some(10));
        assert_eq!(stat.activity.major_faults, Some(12));
        let shortened = parse(&fixture(42, "a", 45)).unwrap();
        assert!(shortened.activity.resident_pages.is_none());
        assert!(shortened.activity.virtual_bytes.is_none());
        let wire = serde_json::to_string(&stat).unwrap();
        assert!(!wire.contains("activity"));
    }

    #[test]
    fn parentheses_and_newlines_in_comm_do_not_shift_identity_fields() {
        let value = parse(&fixture(42, "a ) (b\nname", 12345)).unwrap();
        assert_eq!(value.pid, 42);
        assert_eq!(value.state, 'S');
        assert_eq!(value.threads, Some(0));
        assert_eq!(value.start, 12345);
        assert_eq!(value.group, 10);
        assert_eq!(value.tty, 34817);
        assert_eq!(value.name, "a ) (b\nname");
        assert!(parse(b"42 (short) S 1").is_err());
        assert!(parse(b"42 no parentheses").is_err());
    }
}
