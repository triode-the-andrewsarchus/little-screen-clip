//! Generate ordinary, independent declarations for one interface role.
//! These are convenient starting points, not protocol implementations.
use super::*;

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub(in crate::text_editor::builder::ports) enum Bundle {
    #[default]
    Stream,
    Handshake,
    Spi,
    Clock,
}

impl Bundle {
    pub const ALL: [Self; 4] = [Self::Stream, Self::Handshake, Self::Spi, Self::Clock];

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::Handshake => "bus",
            Self::Spi => "spi",
            Self::Clock => "sys",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Stream => "Ready and valid",
            Self::Handshake => "Request and acknowledge",
            Self::Spi => "SPI",
            Self::Clock => "Clock and reset",
        }
    }

    pub fn roles(self) -> [&'static str; 2] {
        match self {
            Self::Stream | Self::Handshake => ["Receiver", "Sender"],
            Self::Spi => ["Peripheral", "Controller"],
            Self::Clock => ["Input", "Output"],
        }
    }

    fn signals(self) -> &'static [(&'static str, bool)] {
        match self {
            Self::Stream => &[("data", false), ("valid", false), ("ready", true)],
            Self::Handshake => &[("req", false), ("ack", true)],
            Self::Spi => &[
                ("sclk", false),
                ("cs_n", false),
                ("mosi", false),
                ("miso", true),
            ],
            Self::Clock => &[("clk", false), ("reset_n", false)],
        }
    }
}

impl Form {
    pub fn signals(&self) -> impl Iterator<Item = (String, Direction, Width)> + '_ {
        self.bundle.signals().iter().map(|&(key, reverse)| {
            let prefix = self.name.trim().trim_end_matches('_');
            let name = if prefix.is_empty() {
                key.to_owned()
            } else {
                format!("{prefix}_{key}")
            };
            let dir = if reverse ^ self.dir.right() {
                Direction::Output
            } else {
                Direction::Input
            };
            let width = if key == "data" {
                self.width.clone()
            } else {
                Width::Bits(1)
            };
            (name, dir, width)
        })
    }
}

impl Page {
    pub fn add_bundle(&self, s: &str, form: &Form) -> Option<String> {
        if !plain(&form.section) {
            return None;
        }
        let mut lines = Vec::new();
        for (name, dir, width) in form.signals() {
            if !self.valid_name(&name, None) {
                return None;
            }
            lines.push(self.port_line(&name, dir, &width)?);
        }
        if self.ports.len() + self.params.len() + lines.len() > 512 {
            return None;
        }
        let prefix = if self.vhdl { "--#" } else { "//#" };
        let class = match form.bundle {
            Bundle::Clock => "clocks",
            Bundle::Handshake => "control",
            _ => "data",
        };
        let heading = form.section.trim();
        lines.insert(0, format!("{prefix} {{{{{class}|{heading}}}}}"));
        let last = lines.len() - 1;
        for line in &mut lines[1..last] {
            line.push_str(self.sep());
        }
        let prev = self.groups.last().map(|g| (&g.span, g.separator));
        Some(patches(s, self.append(s, &self.body, prev, &lines)?))
    }
}
