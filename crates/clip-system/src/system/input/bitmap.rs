use std::io;

#[derive(Clone, Copy, Debug)]
pub(in crate::system) enum Capability {
    Keys,
    Relative,
    Absolute,
    Switches,
    Lights,
    Feedback,
    Properties,
}

/// Consecutive codes starting at the given Linux input UAPI offset. Leave
/// holes unnamed so that newly assigned codes are still visible by number.
type Names = &'static [(usize, &'static [&'static str])];
const KEYS: Names = &[
    (
        1,
        &[
            "Esc",
            "1",
            "2",
            "3",
            "4",
            "5",
            "6",
            "7",
            "8",
            "9",
            "0",
            "−",
            "=",
            "Backspace",
            "Tab",
        ],
    ),
    (
        16,
        &[
            "Q",
            "W",
            "E",
            "R",
            "T",
            "Y",
            "U",
            "I",
            "O",
            "P",
            "[",
            "]",
            "Enter",
            "Left Ctrl",
        ],
    ),
    (
        30,
        &[
            "A",
            "S",
            "D",
            "F",
            "G",
            "H",
            "J",
            "K",
            "L",
            ";",
            "'",
            "`",
            "Left Shift",
            "\\",
        ],
    ),
    (44, &["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"]),
    (54, &["Right Shift", "Num *"]),
    (56, &["Left Alt", "Space", "Caps Lock"]),
    (
        59,
        &[
            "F1",
            "F2",
            "F3",
            "F4",
            "F5",
            "F6",
            "F7",
            "F8",
            "F9",
            "F10",
            "Num Lock",
            "Scroll Lock",
        ],
    ),
    (
        71,
        &[
            "Num 7", "Num 8", "Num 9", "Num −", "Num 4", "Num 5", "Num 6", "Num +", "Num 1",
            "Num 2", "Num 3", "Num 0", "Num .",
        ],
    ),
    (87, &["F11", "F12"]),
    (
        96,
        &["Num Enter", "Right Ctrl", "Num /", "SysRq", "Right Alt"],
    ),
    (
        102,
        &[
            "Home",
            "Up",
            "Page up",
            "Left",
            "Right",
            "End",
            "Down",
            "Page down",
            "Insert",
            "Delete",
            "Macro",
        ],
    ),
    (113, &["Mute", "Volume down", "Volume up", "Power"]),
    (119, &["Pause"]),
    (125, &["Left Meta", "Right Meta", "Compose"]),
    (142, &["Sleep", "Wake"]),
    (
        163,
        &[
            "Next track",
            "Play/pause",
            "Previous track",
            "Stop",
            "Record",
        ],
    ),
    (212, &["Camera"]),
    (224, &["Brightness down", "Brightness up"]),
    (248, &["Mute microphone"]),
    (
        0x110,
        &[
            "Left button",
            "Right button",
            "Middle button",
            "Side",
            "Extra",
            "Forward",
            "Back",
            "Task",
        ],
    ),
    (0x120, &["Trigger", "Thumb", "Thumb 2"]),
    (
        0x130,
        &[
            "South",
            "East",
            "C",
            "North",
            "West",
            "Z",
            "L",
            "R",
            "L2",
            "R2",
            "Select",
            "Start",
            "Mode",
            "Left thumb",
            "Right thumb",
        ],
    ),
    (0x149, &["Stylus 3", "Touch", "Stylus", "Stylus 2"]),
    (
        0x220,
        &["D-pad up", "D-pad down", "D-pad left", "D-pad right"],
    ),
];
const RELATIVE: Names = &[
    (
        0,
        &[
            "X",
            "Y",
            "Z",
            "Rx",
            "Ry",
            "Rz",
            "Horizontal wheel",
            "Dial",
            "Wheel",
            "Other",
        ],
    ),
    (
        11,
        &["High-resolution wheel", "High-resolution horizontal wheel"],
    ),
];
const ABSOLUTE: Names = &[
    (
        0,
        &[
            "X", "Y", "Z", "Rx", "Ry", "Rz", "Throttle", "Rudder", "Wheel", "Gas", "Brake",
        ],
    ),
    (
        16,
        &[
            "Hat 0 X",
            "Hat 0 Y",
            "Hat 1 X",
            "Hat 1 Y",
            "Hat 2 X",
            "Hat 2 Y",
            "Hat 3 X",
            "Hat 3 Y",
            "Pressure",
            "Distance",
            "Tilt X",
            "Tilt Y",
            "Tool width",
        ],
    ),
    (32, &["Volume", "Profile", "Sound profile"]),
    (
        47,
        &[
            "Touch slot",
            "Touch major",
            "Touch minor",
            "Width major",
            "Width minor",
            "Orientation",
            "Touch X",
            "Touch Y",
            "Tool type",
            "Blob ID",
            "Tracking ID",
            "Touch pressure",
            "Hover distance",
            "Tool X",
            "Tool Y",
        ],
    ),
];
const SWITCHES: Names = &[(
    0,
    &[
        "Lid",
        "Tablet mode",
        "Headphones",
        "Radio block",
        "Microphone",
        "Dock",
        "Line out",
        "Physical jack",
        "Video out",
        "Camera cover",
        "Keypad slide",
        "Proximity",
        "Rotation lock",
        "Line in",
        "Mute device",
        "Pen",
        "Machine cover",
        "USB audio",
    ],
)];
const LIGHTS: Names = &[(
    0,
    &[
        "Num Lock",
        "Caps Lock",
        "Scroll Lock",
        "Compose",
        "Kana",
        "Sleep",
        "Suspend",
        "Mute",
        "Other",
        "Mail",
        "Charging",
    ],
)];
const FEEDBACK: Names = &[
    (
        0x50,
        &[
            "Rumble",
            "Periodic",
            "Constant",
            "Spring",
            "Friction",
            "Damper",
            "Inertia",
            "Ramp",
            "Square",
            "Triangle",
            "Sine",
            "Rising sawtooth",
            "Falling sawtooth",
            "Custom",
        ],
    ),
    (0x60, &["Gain", "Autocenter"]),
];
const PROPERTIES: Names = &[(
    0,
    &[
        "Pointer",
        "Direct input",
        "Button pad",
        "Partial multitouch",
        "Top buttons",
        "Pointing stick",
        "Accelerometer",
        "Pressure pad",
    ],
)];

impl Capability {
    fn table(self) -> (usize, Names) {
        match self {
            Self::Keys => (768, KEYS),
            Self::Relative => (16, RELATIVE),
            Self::Absolute => (64, ABSOLUTE),
            Self::Switches => (32, SWITCHES),
            Self::Lights => (16, LIGHTS),
            Self::Feedback => (128, FEEDBACK),
            Self::Properties => (32, PROPERTIES),
        }
    }

    pub(in crate::system) fn codes(self, raw: &str) -> io::Result<Vec<usize>> {
        set_bits(raw, self.table().0)
    }

    pub(in crate::system) fn name(self, bit: usize) -> Option<&'static str> {
        self.table()
            .1
            .iter()
            .find_map(|(start, group)| group.get(bit.checked_sub(*start)?).copied())
    }

    pub(in crate::system) fn describe(self, raw: &str) -> io::Result<String> {
        let mut bits = self.codes(raw)?;
        if bits.is_empty() {
            return Ok("None advertised".into());
        }
        let total = bits.len();
        let mut labels = Vec::new();
        if matches!(self, Self::Keys) {
            group_keys(&mut bits, &mut labels);
        }
        let mut other = Vec::new();
        for bit in bits {
            if let Some(name) = self.name(bit) {
                labels.push(name.into());
            } else {
                other.push(format!("0x{bit:02x}"));
            }
        }
        if !other.is_empty() {
            labels.push(other.join(" "));
        }
        let unit = if total == 1 { "code" } else { "codes" };
        Ok(format!("{total} {unit} · {}", labels.join(" · ")))
    }
}

fn group_keys(bits: &mut Vec<usize>, labels: &mut Vec<String>) {
    for (label, ranges) in [
        ("Letters", &[(16, 25), (30, 38), (44, 50)][..]),
        ("Number row", &[(2, 11)][..]),
        ("Function keys", &[(59, 68), (87, 88), (183, 194)][..]),
    ] {
        let before = bits.len();
        bits.retain(|&bit| {
            !ranges
                .iter()
                .any(|&(first, last)| (first..=last).contains(&bit))
        });
        if before > bits.len() {
            labels.push(format!("{label} ({})", before - bits.len()));
        }
    }
}

/// Sysfs emits the most significant word first and keeps interior zeroes.
/// Linux splits 64-bit words for 32-bit compatibility readers.
fn set_bits(raw: &str, limit: usize) -> io::Result<Vec<usize>> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid input capability bitmap",
        )
    };
    let width = usize::BITS as usize;
    let mut bits = Vec::new();
    for (index, word) in raw.split_ascii_whitespace().rev().enumerate() {
        if index * width >= limit
            || word.len() > width / 4
            || !word.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        let mut value = usize::from_str_radix(word, 16).map_err(|_| invalid())?;
        while value != 0 {
            let bit = index * width + value.trailing_zeros() as usize;
            if bit >= limit {
                return Err(invalid());
            }
            bits.push(bit);
            value &= value - 1;
        }
    }
    if raw.trim().is_empty() {
        return Err(invalid());
    }
    Ok(bits)
}

pub(super) fn events(raw: &str) -> io::Result<String> {
    let raw = raw.trim();
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid input event-type bitmap",
        ));
    }
    // EV_MAX is 0x1f: one 32-bit word on both 32- and 64-bit kernels.
    let mask = u32::from_str_radix(raw, 16).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Input event bitmap exceeds EV_MAX",
        )
    })?;
    // Lead with the capabilities. Synchronization markers are less useful
    // than keys, switches and axes in the limited space of a preview.
    let names = (1..32)
        .chain([0])
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|bit| match bit {
            0 => "Sync markers (EV_SYN)".into(),
            1 => "Keys or buttons (EV_KEY)".into(),
            2 => "Relative axes (EV_REL)".into(),
            3 => "Absolute axes (EV_ABS)".into(),
            4 => "Other events (EV_MSC)".into(),
            5 => "Switches (EV_SW)".into(),
            17 => "LED control (EV_LED)".into(),
            18 => "Sound output (EV_SND)".into(),
            20 => "Auto-repeat (EV_REP)".into(),
            21 => "Force feedback (EV_FF)".into(),
            22 => "Power controls (EV_PWR)".into(),
            23 => "Force feedback status (EV_FF_STATUS)".into(),
            _ => format!("Event type {bit}"),
        })
        .collect::<Vec<String>>();
    Ok(if names.is_empty() {
        "No event types advertised".into()
    } else {
        names.join(" · ")
    })
}
pub(super) fn bus(raw: &str) -> io::Result<String> {
    let id = u16::from_str_radix(raw.trim(), 16)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid input bus ID"))?;
    let name = match id {
        1 => "PCI",
        3 => "USB",
        5 => "Bluetooth",
        6 => "Virtual",
        0x11 => "i8042",
        0x18 => "I²C",
        0x19 => "Host",
        0x1c => "SPI",
        _ => "Other input bus",
    };
    Ok(format!("{name} (0x{id:04x})"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_masks_keep_interior_zeroes_and_describe_declared_codes() {
        let encode = |codes: &[usize]| {
            let width = usize::BITS as usize;
            let mut words = vec![0usize; codes.iter().max().unwrap() / width + 1];
            for &bit in codes {
                words[bit / width] |= 1 << (bit % width);
            }
            words
                .into_iter()
                .rev()
                .map(|n| format!("{n:x}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (kind, bits, expected) in [
            (
                Capability::Keys,
                &[0x110, 0x111, 0x112][..],
                "Left button · Right button · Middle button",
            ),
            (
                Capability::Keys,
                &[2, 3, 30, 44, 68, 88],
                "Letters (2) · Number row (2) · Function keys (2)",
            ),
            (
                Capability::Relative,
                &[0, 1, 8, 11],
                "X · Y · Wheel · High-resolution wheel",
            ),
            (
                Capability::Absolute,
                &[24, 53, 54],
                "Pressure · Touch X · Touch Y",
            ),
            (Capability::Lights, &[0, 1], "Num Lock · Caps Lock"),
            (Capability::Switches, &[0, 1], "Lid · Tablet mode"),
            (Capability::Feedback, &[0x50, 0x60], "Rumble · Gain"),
            (
                Capability::Properties,
                &[1, 6],
                "Direct input · Accelerometer",
            ),
            (Capability::Keys, &[0x2ff], "0x2ff"),
        ] {
            let result = kind.describe(&encode(bits)).unwrap();
            assert!(result.ends_with(expected), "{result}");
        }
        assert_eq!(Capability::Keys.describe("0").unwrap(), "None advertised");
        let full = Capability::Keys
            .describe(&encode(&(0..=767).collect::<Vec<_>>()))
            .unwrap();
        assert!(
            full.starts_with("768 codes · Letters (26) · Number row (10) · Function keys (24)")
        );
        assert!(full.contains("Mute microphone"));
        assert!(full.ends_with("0x2ff"));
        for raw in ["", "1 0", "+1", "x", "10000", "0x01"] {
            assert!(Capability::Relative.describe(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn categories_are_capabilities_not_live_input_or_device_class_guesses() {
        assert_eq!(
            events("1b").unwrap(),
            "Keys or buttons (EV_KEY) · Absolute axes (EV_ABS) · Other events (EV_MSC) · Sync markers (EV_SYN)"
        );
        assert!(events("220026").unwrap().contains("EV_FF"));
        assert_eq!(events("80000000").unwrap(), "Event type 31");
        for raw in ["", "1 0", "-1", "0x1", "100000000"] {
            assert!(events(raw).is_err());
        }
        assert_eq!(bus("0005").unwrap(), "Bluetooth (0x0005)");
    }
}
