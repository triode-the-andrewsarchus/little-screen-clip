//! Descriptions belong to the finder. Navigation order and page indices come
//! from the actual tab lists, so adding or moving a page cannot misroute it.
use super::{Category, Tools, WorkbenchView, art, network};
use std::sync::LazyLock;

// Page name, visible purpose, extra search terms (including retired names).
#[rustfmt::skip]
const DESCRIPTIONS: &[(&str, &str, &str)] = &[
    ("Keyboard tester", "Check physical keys and simultaneous presses", "keyboard rollover numpad switch"),
    ("Webcam", "Preview a camera and take a picture", "webcam capture photo v4l2"),
    ("Globe and solar system", "Explore Earth, maps, planets and the night sky", "geography globe astronomy terrain orbits"),
    ("Antenna coverage", "Estimate radio reception over terrain", "rf signal propagation path loss LoRa VHF UHF link budget"),
    ("HackRF", "Tune a receive-only radio and inspect the waterfall", "sdr spectrum radio am fm sideband"),
    ("Harness Maker", "Design wiring harnesses, inspect connector faces and plan continuity tests", "pinout bench wireviz wires harness bom connector cable pinout continuity solder mating din trs insert xlr de9 db9 db25 eurorack usb ide sata atx dvi hdmi vga displayport dp ps2 firewire ethernet rj45 sd microsd cf cfexpress lvds edp rs232 rs422 rs485 jtag swd"),
    ("Standard", "Evaluate expressions, plot functions and convert units", "algebra integral derivative sage woxi giac conversion"),
    ("Difference equations", "Model signals and design filters", "recurrence dsp z plane sweep response pole zero biquad q15 q31 fixed point fir iir coefficients"),
    ("Bit math", "Edit bits, swap bytes and inspect IEEE floats", "endian endianness binary crc parity flags"),
    ("Electronics", "Read component markings and solve circuits", "capacitor resistor bands inductor voltage ohm rlc op amp filter pcb 555 timer buck boost network impedance trace awg heatsink"),
    ("Uncertainty", "Estimate outcomes from ranges and probabilities", "monte carlo unsure sensitivity correlation tornado variance"),
    ("Programmer", "Convert bases, factor integers and do modular math", "prime combinations gcd lcm"),
    ("Herbie", "Find more accurate floating-point expressions", "fpcore precision rounding numerical"),
    ("Geometry", "Draw shapes and measure distances and areas", "polygon circle rectangle perimeter cad sketch tangent perpendicular voronoi delaunay triangulation dxf svg"),
    ("Character lookup", "Explore Unicode symbols by shape or name", "glyph emoji codepoint"),
    ("Word lookup", "Look up definitions, pronunciation, synonyms and rhymes", "sounds word explorer homophones antonyms dictionary thesaurus etymology"),
    ("Text analysis", "Check writing, count words and find repeated phrases", "frequency readability"),
    ("Word finder", "Find anagrams and match words to a pattern", "crossword wildcards blanks rack"),
    ("Scansion", "See stress and meter aligned with each syllable", "prosodic poetry verse"),
    ("Unicode", "Inspect code points, graphemes and normalization", "encoding utf combining"),
    ("Translate", "Translate text offline to or from English", "translation languages"),
    ("Screen ruler", "Measure pixels, distances and angles on a display", "size dimensions"),
    ("Color picker", "Sample a pixel or the average and most common colors", "eyedropper hex rgb screen"),
    ("Palette maker", "Connect ramps and recolor an image", "dither posterize nodes extract"),
    ("Composition", "Crop a photo with framing guides", "thirds aspect ratio"),
    ("Color lab", "Mix light or paint and compare contrast", "blend harmony"),
    ("Color vision", "Preview color blindness and compare with the original", "simulation accessibility blink"),
    ("Gradients", "Edit color stops and export dithered ramps", "css png interpolation"),
    ("Compare", "Split, blink or inspect differences between images", "diff"),
    ("Pixel art", "Reduce colors and preview tiles in a sprite sheet", "animation palette"),
    ("Typography", "Compare typefaces, spacing and glyph coverage", "fonts ligatures kerning"),
    ("Lighting", "Relight a photo or study shading on a model", "ic-light iclight reference"),
    ("Textures", "Procedural textures · planned", "noise"),
    ("Quick info", "See IP addresses, link speeds and traffic per interface", "mac wan local dns"),
    ("Health", "Track overall traffic and connection quality", "bandwidth latency"),
    ("Latency", "Compare response times and check for bufferbloat", "jitter"),
    ("Ping", "Track round-trip time and packet loss", "icmp interval"),
    ("Connections", "Filter local sockets by protocol, process or state", "ports tcp udp"),
    ("DNS", "Look up records or reverse an IP address", "resolver nameserver mx aaaa txt"),
    ("LAN speed", "Test upload and download against a configured server", "throughput iperf"),
    ("Calculators", "Explore subnets and estimate transfer times", "network subnet cidr netmask bandwidth"),
    ("Wake-on-LAN", "Wake saved devices with a magic packet", "wol mac"),
    ("HTTP", "Send a request and inspect headers and response data", "https rest api post"),
    ("TLS", "Inspect a certificate chain and expiration dates", "ssl expiry"),
    ("URL", "Decode a web address and inspect query parameters", "percent encoding uri"),
    ("Services", "View local mDNS advertisements", "bonjour discovery"),
    ("Events", "Review changes to interfaces, routes and DNS", "history log"),
    ("Wi-Fi", "Wireless network tools · planned", "wifi"),
    ("Regex", "Test a regular expression and preview replacements", "regexp captures pattern"),
    ("Structured data", "Convert documents, structure definitions and bytes", "format pretty JSON YAML XML TOML CSV Cap’n Proto capnp protobuf protocol buffers C struct schema binary"),
    ("Encode", "Encode and decode text, Base64 and hex", "escape bytes"),
    ("Hashes", "Calculate or verify a file or text checksum", "sha1 sha256 sha512 sha-1 sha-256 sha-512 md5 digest"),
    ("Timestamp", "Convert Unix time, local dates and UTC", "epoch iso nanoseconds"),
    ("UUID", "Generate or inspect random and time-ordered IDs", "guid v4 v7"),
    ("Systemd", "Create a service and timer and preview run times", "generator schedule calendar unit"),
    ("SQLite", "Query a local table with SQL", "database csv"),
    ("Generate", "Build tables with typed fields, sequences and random values", "synthetic generator seed lorem ipsum json csv tsv sql database schema mock records timestamps email"),
    ("Live rig", "Route microphones, an instrument and a pedal loop", "record stereo guitar pipewire nam ir"),
    ("Tuner", "Follow pitch over time and adjust piano tuning", "stretch guitar bass vibrato cents"),
    ("Spectrum", "Inspect frequencies and the scrolling waterfall", "fft spectrogram peaks"),
    ("Stereo & loudness", "Check levels, balance and channel correlation", "meters phase"),
    ("Generator", "Preview and send test tones or noise", "oscillator signal waveform"),
    ("Music & tempo", "Compare notes, intervals and beat subdivisions", "bpm frequency pitch delay"),
    ("Drums", "Play an acoustic kit, balance lug pitches and position microphones", "percussion snare cymbal drumhead hi-hat bass kick tom timpani taiko rototom microphone drum tuner"),
    ("Fretboard", "Explore guitar and bass tunings, string tension and pickup harmonics", "multiscale neck strings pickups frets gauges intervals chords scales"),
    ("MIDI", "Monitor notes, controllers and per-note expression", "mpe nrpn cc clock messages"),
    ("Multisampler", "Capture notes, set loops and export an instrument", "sampler sample soundfont sfz midi multisample"),
    ("Date math", "Add durations and count business days", "calendar weekdays"),
    ("World clocks", "Plan a meeting across time zones", "timezone daylight saving dst"),
    ("Timers", "Run countdowns, a stopwatch or a Pomodoro session", "laps"),
    ("Task log", "Track time spent on activities", "timesheet tracking sessions"),
    ("Timecode", "Convert between frames, frame rates and durations", "fps smpte drop frame"),
    ("Elements", "Explore the periodic table and element properties", "chemistry atomic number spectrum emission absorption phase orbitals isotope decay heatmap bond alloy"),
    ("Formula mass", "Calculate molar mass and chemical composition", "chemistry molecular moles balance equation stoichiometry ionic redox isotope dilution concentration molarity"),
    ("Constants", "Look up physical constants and use them in a calculation", "physics"),
    ("Astronomy", "Find sunrise, sunset, moon positions and eclipses", "solar lunar twilight sky map stars planisphere satellite tle iss analemma shadow"),
    ("Optics", "Explore lens distortion and chromatic aberration", "focus focal length ray tracer prism mirror glass optical bench diffraction airy crop"),
    ("Waves", "Convert frequency, wavelength and period", "sound speed interference ripple tank phased array doppler snell brewster reflection"),
    ("Speaker box", "Model the response of a sealed or vented enclosure", "subwoofer ported driver"),
    ("Table", "Import, edit and filter rows of data", "csv tsv clipboard"),
    ("Statistics", "Summarize columns and inspect samples", "mean median standard deviation"),
    ("Chart", "Plot a scatter, line or bar chart", "graph axes"),
    ("Distribution", "Inspect a histogram, quartiles and a box plot", "bins"),
    ("Matrix", "Compare columns in a correlation heatmap", "heat map"),
    ("Curve fit", "Fit a linear or quadratic model and inspect residuals", "regression predict"),
];

pub(in crate::tools) struct Entry {
    pub id: String,
    pub subpage: Option<(&'static crate::tools::standalone::Subtools, usize)>,
    pub category: Category,
    pub index: usize,
    pub section: &'static str,
    pub name: &'static str,
    pub purpose: &'static str,
    searchable: String,
}

pub(in crate::tools) static ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let mut entries = Vec::new();
    for (_, section, title, _) in crate::WorkbenchApp::SECTIONS {
        let WorkbenchView::Tools(category) = section else {
            continue;
        };
        let labels = match category {
            Category::Networking => network::Network::labels(),
            Category::Art => art::Art::labels(),
            _ => Tools::labels(category),
        };
        for (index, name) in labels.into_iter().enumerate() {
            let (_, purpose, aliases) = DESCRIPTIONS
                .iter()
                .copied()
                .find(|item| item.0 == name)
                .unwrap_or((name, "", ""));
            entries.push(Entry {
                id: super::standalone::slug(name),
                subpage: None,
                category,
                index,
                section: title,
                name,
                purpose,
                searchable: format!("{name} {title} {purpose} {aliases}").to_lowercase(),
            });
            if let Some(group) = super::standalone::group(name) {
                for (page, &label) in group.labels.iter().enumerate() {
                    entries.push(Entry {
                        id: super::standalone::slug(label),
                        subpage: Some((group, page)),
                        category,
                        index,
                        section: title,
                        name: label,
                        purpose: name,
                        searchable: format!("{label} {name} {title}").to_lowercase(),
                    });
                }
            }
        }
    }
    entries
});

pub(super) fn matches(query: &str, suggested: Option<&str>) -> Vec<&'static Entry> {
    let mut entries: Vec<_> = ENTRIES
        .iter()
        .filter(|entry| {
            (!query.is_empty() || entry.subpage.is_none())
                && query
                    .split_whitespace()
                    .all(|word| entry.searchable.contains(word))
        })
        .collect();
    if query.is_empty() {
        entries.sort_by_key(|entry| Some(entry.name) != suggested);
    } else {
        entries.sort_by_key(|entry| {
            (
                !entry.name.eq_ignore_ascii_case(query),
                !entry.searchable.starts_with(query),
            )
        });
    }
    entries
}

#[test]
fn every_result_explains_its_purpose_and_can_be_found_by_its_tab_name() {
    assert_eq!(matches("", None).len(), DESCRIPTIONS.len());
    for entry in ENTRIES.iter() {
        assert!(!entry.purpose.is_empty(), "{}", entry.name);
        let found = matches(&entry.name.to_lowercase(), None);
        assert_eq!(found[0].name, entry.name);
    }
}

#[test]
fn tasks_lead_to_their_tools_even_after_merging_word_pages() {
    for (query, page) in [
        ("sounds", "Word lookup"),
        ("word explorer", "Word lookup"),
        ("homophones", "Word lookup"),
        ("thesaurus", "Word lookup"),
        ("rhymes", "Word lookup"),
        ("checksum", "Hashes"),
        ("piano tuning", "Tuner"),
        ("speaker enclosure", "Speaker box"),
        ("service generator", "Systemd"),
        ("packet loss", "Ping"),
        ("blink images", "Compare"),
        ("daylight saving", "World clocks"),
        ("subnets", "Calculators"),
        ("nrpn", "MIDI"),
    ] {
        assert_eq!(
            matches(query, None).first().map(|entry| entry.name),
            Some(page),
            "{query}"
        );
    }
}
