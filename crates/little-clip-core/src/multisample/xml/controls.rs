//! The first explicitly configured filter and voice limit, plus the complete
//! modulation inventory. A UI binding is not a route from a modulator.
use super::Node;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct Controls {
    pub waveforms: BTreeSet<String>,
    pub polyphony: Option<u32>,
    pub filter: Option<String>,
    pub cutoff: Option<f64>,
    pub resonance: Option<f64>,
    pub sound_type: Option<String>,
    pub envelopes: usize,
    pub lfos: usize,
    pub routes: usize,
    pub effects: usize,
    pub arpeggiator: bool,
    pub sequencer: bool,
}

impl Controls {
    pub(super) fn read(root: Node<'_, '_>) -> Self {
        let mut info = Self {
            sound_type: root.attribute("category").map(str::to_owned),
            ..Default::default()
        };
        for n in root.descendants().filter(Node::is_element) {
            match n.tag_name().name() {
                "arpeggiator" => info.arpeggiator = true,
                "sequence" => info.sequencer = true,
                "effect" => info.effect(n),
                "envelope" => info.envelopes += 1,
                "lfo" => info.lfos += 1,
                "binding" if n.ancestors().any(|n| n.has_tag_name("modulators")) => {
                    info.routes += 1
                }
                "oscillator" => {
                    if let Some(value) = n.attribute("waveform") {
                        info.waveforms.insert(value.to_owned());
                    }
                }
                _ => {}
            }
            if info.polyphony.is_none() {
                info.polyphony = n
                    .attribute("polyphony")
                    .and_then(|v| v.parse().ok())
                    .filter(|&v| v > 0);
            }
        }
        info
    }

    fn effect(&mut self, n: Node<'_, '_>) {
        self.effects += 1;
        let kind = n.attribute("type").unwrap_or_default();
        if self.filter.is_some()
            || !matches!(
                kind,
                "lowpass"
                    | "lowpass_1pl"
                    | "bandpass"
                    | "highpass"
                    | "hipass"
                    | "highpass_1pl"
                    | "hipass_1pl"
                    | "notch"
            )
        {
            return;
        }
        self.filter = Some(kind.to_owned());
        self.cutoff = n.attribute("frequency").and_then(|s| s.parse().ok());
        self.resonance = n.attribute("resonance").and_then(|s| s.parse().ok());
    }
}
