//! Shared menu, routing keys and output trims. Keep the existing names
//! stable for saved routes. Off and custom always bookend each list.
use std::path::Path;

enum Source {
    Embedded(&'static [u8]),
    Community(&'static str),
    Custom,
    Off,
}

pub struct Preset {
    pub label: &'static str,
    pub group: &'static str,
    source: Source,
    pub(super) trim: f32,
}

impl Preset {
    const fn new(label: &'static str, group: &'static str, source: Source, trim: f32) -> Self {
        Self {
            label,
            group,
            source,
            trim,
        }
    }
}

const OFF: Preset = Preset::new("Off", "", Source::Off, 0.);
macro_rules! asset {
    ($name:literal, $group:literal, $file:literal, $trim:expr) => {
        Preset::new(
            $name,
            $group,
            Source::Embedded(include_bytes!(concat!(
                "../../../../assets/live_audio/",
                $file
            ))),
            $trim,
        )
    };
}

pub const AMPS: &[Preset] = &[
    OFF,
    asset!("Glass · clean", "Guitar heads", "glass.nam", 0.),
    asset!("Ember · crunch", "Guitar heads", "ember.nam", 0.),
    asset!("Monolith · lead", "Guitar heads", "monolith.nam", 0.),
    asset!("Lantern · edge", "Guitar heads", "lantern.nam", 0.),
    asset!("Forge · tight", "Guitar heads", "forge.nam", 0.),
    asset!(
        "Clean · guitar + cab",
        "Guitar rigs · cab included",
        "riffsmith-clean.nam",
        0.
    ),
    asset!(
        "Heavy · guitar + cab",
        "Guitar rigs · cab included",
        "riffsmith-distorted.nam",
        -12.
    ),
    asset!("Harbor · clean", "Bass heads", "harbor.nam", 0.),
    asset!(
        "Clean · bass + cab",
        "Bass rigs · cab included",
        "riffsmith-bass-clean.nam",
        -9.
    ),
    asset!(
        "Driven · bass + cab",
        "Bass rigs · cab included",
        "riffsmith-bass-distorted.nam",
        -12.
    ),
    asset!(
        "Copper · tube DI",
        "Bass preamps & pedals",
        "copper.nam",
        0.
    ),
    asset!(
        "Divide · split drive",
        "Bass preamps & pedals",
        "divide.nam",
        0.
    ),
    Preset::new(
        "dUg DP-3X",
        "Bass preamps & pedals",
        Source::Community("dp3x.nam"),
        -8.,
    ),
    Preset::new(
        "HM-2 · bass boost",
        "Drive pedals",
        Source::Community("hm2.nam"),
        -12.,
    ),
    Preset::new("Custom NAM", "", Source::Custom, 0.),
];

pub const CABS: &[Preset] = &[
    OFF,
    asset!("Vintage 4×12", "Guitar", "vintage.wav", -24.),
    asset!("Modern 4×12", "Guitar", "modern.wav", -21.),
    asset!("Open 1×10", "Guitar", "guitar-1x10-open.wav", -12.),
    asset!("Open 1×12", "Guitar", "guitar-1x12-open.wav", -13.),
    asset!("Closed 2×12", "Guitar", "guitar-2x12-closed.wav", -19.),
    asset!("Ported 1×15", "Bass", "bass-1x15-ported.wav", -23.),
    asset!("Closed 2×10", "Bass", "bass-2x10-closed.wav", -17.),
    asset!("4×10 + horn", "Bass", "bass-4x10-ported-horn.wav", -22.),
    asset!("Closed 8×10", "Bass", "bass-8x10-closed.wav", -19.),
    Preset::new("Custom WAV", "", Source::Custom, 0.),
];

pub fn cabinet_trim(index: usize) -> f32 {
    CABS[index].trim
}

#[derive(Default, Clone)]
pub struct Choice {
    pub index: usize,
    pub file: String,
}
impl Choice {
    pub fn validate(&self, rate: u32, presets: &[Preset]) -> Result<(), String> {
        let item = &presets[self.index];
        if matches!(item.source, Source::Custom) {
            if self.file.trim().is_empty() {
                return Err(format!("Enter a file path for {}", item.label));
            }
        } else if self.index != 0 && rate != 48_000 {
            return Err("Set the rig and PipeWire to 48 kHz for the bundled presets.".into());
        }
        Ok(())
    }

    pub(super) fn read(&self, presets: &[Preset]) -> Result<Vec<u8>, String> {
        use little_clip_core::file_source::read_file_snapshot;
        match presets[self.index].source {
            Source::Embedded(data) => Ok(data.to_vec()),
            Source::Custom => read_file_snapshot(Path::new(self.file.trim()), 32 << 20),
            Source::Off => Err("No model selected".into()),
            // These separately licensed models are standalone data files.
            Source::Community(name) => {
                let rel = Path::new("assets/live_audio/community").join(name);
                let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(&rel);
                read_file_snapshot(&source, 32 << 20)
                    .or_else(|_| {
                        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                        read_file_snapshot(
                            &exe.with_file_name("assets")
                                .join("live_audio/community")
                                .join(name),
                            32 << 20,
                        )
                    })
                    .map_err(|e| format!("Could not load {} · {e}", rel.display()))
            }
        }
    }
}
