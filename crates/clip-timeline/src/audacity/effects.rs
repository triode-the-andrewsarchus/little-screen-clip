//! Only recognized built-ins can become processors. Never resolve a plug-in
//! identifier or interpret an opaque state blob from a project as a file path.
use super::{Element, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Builtin {
    BassTreble,
    Compressor,
    Distortion,
    Limiter,
    Phaser,
    Reverb,
    Wahwah,
}

impl Builtin {
    pub const ALL: [Self; 7] = [
        Self::BassTreble,
        Self::Compressor,
        Self::Distortion,
        Self::Limiter,
        Self::Phaser,
        Self::Reverb,
        Self::Wahwah,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::BassTreble => "Bass and Treble",
            Self::Compressor => "Compressor",
            Self::Distortion => "Distortion",
            Self::Limiter => "Limiter",
            Self::Phaser => "Phaser",
            Self::Reverb => "Reverb",
            Self::Wahwah => "Wahwah",
        }
    }
    pub(super) fn identifier(self) -> String {
        let name = self.name();
        format!("Effect_Audacity_Audacity_{name}_Built-in Effect: {name}")
    }
    pub(super) fn identify(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| id == kind.identifier())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: Builtin,
    pub active: bool,
    /// Default values and detector behavior differ between major versions.
    pub version: u8,
    pub parameters: BTreeMap<String, String>,
}

impl Effect {
    pub(crate) fn valid(&self) -> bool {
        matches!(self.version, 3 | 4)
            && self.parameters.len() <= 64
            && self.parameters.iter().all(|(k, v)| {
                (1..=80).contains(&k.len())
                    && v.len() <= 256
                    && !k.chars().chain(v.chars()).any(char::is_control)
            })
    }
}

/// Bypass the entire chain without losing the enable switch on each device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectChain {
    pub active: bool,
    pub entries: Vec<Effect>,
}

impl Default for EffectChain {
    fn default() -> Self {
        Self {
            active: true,
            entries: Vec::new(),
        }
    }
}

fn active(node: &Element) -> bool {
    !matches!(node.attr("active"), Some("0" | "false" | "no"))
}

impl EffectChain {
    pub fn enabled(&self) -> impl Iterator<Item = &Effect> {
        self.entries.iter().filter(|e| self.active && e.active)
    }
    pub fn valid(&self) -> bool {
        self.entries.len() <= 64 && self.entries.iter().all(Effect::valid)
    }

    pub(super) fn read(parent: &Element, version: u8, offline: &mut Vec<String>) -> Result<Self> {
        let mut chain = Self::default();
        for list in parent.named("effects") {
            chain.active = active(list);
            for item in list.named("effect") {
                let id = item
                    .attr("id")
                    .or_else(|| item.attr("name"))
                    .unwrap_or("Effect");
                if let Some(kind) = Builtin::identify(id) {
                    let mut parameters = BTreeMap::new();
                    for param in item.named("parameters").flat_map(|n| n.named("parameter")) {
                        let key = param.attr("name").ok_or("Missing effect parameter name")?;
                        let value = param
                            .attr("value")
                            .ok_or("Missing effect parameter value")?;
                        parameters.insert(key.to_owned(), value.to_owned());
                    }
                    chain.entries.push(Effect {
                        kind,
                        active: active(item),
                        version,
                        parameters,
                    });
                } else if offline.len() < 1024 {
                    let lane = parent.attr("name").unwrap_or("Master");
                    offline.push(format!("{:.100} · {:.160}", lane, id));
                }
            }
        }
        if !chain.valid() {
            return Err("Invalid or excessive Audacity effect settings".into());
        }
        Ok(chain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_cannot_select_code_or_allocate_unbounded_processors() {
        let foreign = "<effect id='VST_/tmp/Built-in Effect: Reverb'/>";
        let builtin = format!("<effect id='{}'/>", Builtin::Reverb.identifier());
        let mut offline = vec![];
        for count in [1, 65] {
            let xml = format!(
                "<project><effects>{foreign}{}</effects></project>",
                builtin.repeat(count)
            );
            let root = super::super::legacy(xml.as_bytes(), &false.into()).unwrap();
            let chain = EffectChain::read(&root, 4, &mut offline);
            if count == 1 {
                let chain = chain.unwrap();
                assert_eq!(chain.entries.len(), 1);
                assert_eq!(chain.entries[0].kind, Builtin::Reverb);
                assert_eq!(offline.len(), 1);
            } else {
                assert!(chain.is_err());
            }
        }
    }
}
