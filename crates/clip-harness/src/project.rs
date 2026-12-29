//! Source remains the document. Only extra workshop information is stored in a
//! versioned comment. Plain WireViz edits leave even that comment alone.
use crate::{
    catalog::find_connector,
    model::{ConnectorDef, Gender, PinShape},
    wireviz::{
        Conductor, Connector, Endpoint, Harness, PinId,
        edits::{Edit, Editable},
    },
};
use oneyaml::{Mapping, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const PREFIX: &str = "# clip-harness-v1 ";
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    pub pins: u16,
    pub roles: BTreeMap<String, crate::model::PinRole>,
    pub part: String,
    pub profile: String,
    pub plug: bool,
    pub make: String,
    pub mpn: String,
    pub contact: String,
    pub accessory: String,
    pub quantity: u16,
    pub note: String,
    pub mm: u32,
    pub slack: u32,
    pub awg: u8,
    pub strip: u16,
    pub pair: bool,
    pub drain: bool,
    pub required: bool,
    pub splice: bool,
    pub mate: String,
    pub route: String,
    pub position: Option<[i32; 2]>,
}
impl Item {
    pub fn gender(&self) -> Gender {
        if self.plug {
            Gender::Plug
        } else {
            Gender::Receptacle
        }
    }
    pub fn definition(&self) -> Option<&'static ConnectorDef> {
        find_connector(&self.part)
    }
    pub fn physical(def: &ConnectorDef, gender: Gender, profile: &str) -> Self {
        Self {
            part: def.id.into(),
            profile: profile.into(),
            plug: gender == Gender::Plug,
            ..Default::default()
        }
    }
    /// Description used to group this housing in the materials report.
    pub fn description(&self, c: &Connector) -> String {
        if self.splice {
            return "Splice".into();
        }
        if let Some(def) = self.definition() {
            return format!(
                "{} · {}",
                def.short_name,
                def.gender_labels.label(self.gender())
            );
        }
        c.description.clone().unwrap_or_else(|| {
            if c.pins.len() == 1 {
                "1 contact".into()
            } else {
                format!("{} contacts", c.pins.len())
            }
        })
    }
    pub fn cut(&self) -> Option<u64> {
        (self.mm != 0).then_some(u64::from(self.mm) + u64::from(self.slack))
    }
    pub fn cavity(&self, id: &PinId) -> Option<usize> {
        self.definition()?
            .pins
            .iter()
            .position(|p| p.number == pin_text(id) && p.shape != PinShape::MissingKey)
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Build {
    pub items: BTreeMap<String, Item>,
    pub favorites: BTreeMap<String, Item>,
    pub results: BTreeMap<String, String>,
    pub revision: String,
    pub title: String,
}

fn scalar(attrs: &Mapping, key: &str) -> String {
    let Some(value) = attrs.get_str(key) else {
        return String::new();
    };
    if let Some(s) = value.as_str() {
        return s.to_owned();
    }
    if let Some(n) = value.as_f64() {
        return n.to_string();
    }
    String::new()
}

fn imported(attrs: &Mapping) -> Item {
    let factor = match scalar(attrs, "length_unit").to_ascii_lowercase().as_str() {
        "m" => 1000.,
        "cm" => 10.,
        "mm" => 1.,
        "in" => 25.4,
        "ft" => 304.8,
        _ => 0.,
    };
    let awg = if scalar(attrs, "gauge_unit").eq_ignore_ascii_case("awg") {
        scalar(attrs, "gauge").parse().unwrap_or_default()
    } else {
        0
    };
    Item {
        make: scalar(attrs, "manufacturer"),
        mpn: scalar(attrs, "mpn"),
        awg,
        mm: (scalar(attrs, "length").parse::<f64>().unwrap_or_default() * factor).round() as u32,
        ..Default::default()
    }
}

pub fn plain(source: &str) -> &str {
    if source.starts_with(PREFIX) {
        source.split_once('\n').map_or(source, |(_, rest)| rest)
    } else {
        source
    }
}
impl Build {
    pub fn read(source: &str, editor: &Editable) -> Result<Self, String> {
        let mut build: Self =
            if let Some(line) = source.lines().next().and_then(|s| s.strip_prefix(PREFIX)) {
                serde_json::from_str(line).map_err(|e| {
                    format!("Invalid workshop information. Fix the first line in Source. {e}")
                })?
            } else {
                Self::default()
            };
        let h = editor.harness();
        build
            .items
            .retain(|name, _| editor.attributes(name).is_some());
        for name in h
            .connectors
            .iter()
            .map(|c| &c.name)
            .chain(h.cables.iter().map(|c| &c.name))
        {
            let item = build.items.entry(name.clone()).or_default();
            if let Some(attrs) = editor.attributes(name) {
                let native = imported(attrs);
                item.mm = native.mm;
                item.awg = native.awg;
                item.make = native.make;
                item.mpn = native.mpn;
            }
        }
        Ok(build)
    }
    pub fn store(&self, source: &str) -> Result<String, String> {
        // WireViz owns scalar material fields. Store only the additional
        // information, so a source edit cannot be shadowed by a stale copy.
        let mut value = serde_json::json!(self);
        let defaults = serde_json::json!(Item::default());
        for key in ["items", "favorites"] {
            if let Some(items) = value[key].as_object_mut() {
                for item in items.values_mut().filter_map(|i| i.as_object_mut()) {
                    item.retain(|k, v| {
                        defaults[k] != *v
                            && !(key == "items"
                                && matches!(k.as_str(), "mpn" | "make" | "mm" | "awg"))
                    });
                }
                items.retain(|_, v| v.as_object().is_some_and(|m| !m.is_empty()));
            }
        }
        let record = serde_json::to_string(&value).map_err(|e| e.to_string())?;
        let body = plain(source);
        let output = format!("{PREFIX}{record}\n{body}");
        if output.len() > 256 * 1024 {
            return Err("Workshop information would exceed the WireViz document budget".into());
        }
        Ok(output)
    }
}

pub fn pin_text(pin: &PinId) -> String {
    match pin {
        PinId::Number(i) => i.to_string(),
        PinId::Text(s) => s.clone(),
    }
}
pub fn labels(c: &Connector) -> Vec<String> {
    c.pins
        .iter()
        .map(|p| match &p.id {
            PinId::Text(s) if s.parse::<i64>().is_ok() => format!("{s:?}"),
            id => pin_text(id),
        })
        .collect()
}
pub fn terminals(h: &Harness) -> impl Iterator<Item = (Endpoint, String)> + '_ {
    h.cables.iter().enumerate().flat_map(|(cable, c)| {
        (0..c.wires.len())
            .map(move |i| {
                (
                    Endpoint::Cable {
                        cable,
                        conductor: Conductor::Wire(i),
                    },
                    format!("{} · {}", c.name, i + 1),
                )
            })
            .chain(c.shield.iter().map(move |_| {
                (
                    Endpoint::Cable {
                        cable,
                        conductor: Conductor::Shield,
                    },
                    format!("{} · shield", c.name),
                )
            }))
    })
}

#[derive(Clone, Debug)]
pub enum Change {
    Native(Edit),
    Batch(Vec<Edit>),
    Workshop(Build),
    Place {
        name: String,
        item: Item,
        cores: usize,
        shield: bool,
        bundle: bool,
    },
    Remove {
        name: String,
        cable: bool,
    },
    Jumper {
        from: Endpoint,
        to: Endpoint,
    },
}
impl From<Edit> for Change {
    fn from(e: Edit) -> Self {
        Self::Native(e)
    }
}

fn pin_value(number: &str) -> Value {
    number
        .parse::<i64>()
        .ok()
        .filter(|n| n.to_string() == number)
        .map(Value::from)
        .unwrap_or_else(|| Value::from(number))
}
fn production(old: &Item, item: &Item) -> Mapping {
    let mut fields = Mapping::new();
    for (key, prev, next) in [
        ("mpn", &old.mpn, &item.mpn),
        ("manufacturer", &old.make, &item.make),
    ] {
        if prev != next {
            fields.insert(
                Value::from(key),
                if next.is_empty() {
                    Value::Null
                } else {
                    Value::from(next.clone())
                },
            );
        }
    }
    for (key, prev, next, unit) in [
        ("length", old.mm, item.mm, "mm"),
        ("gauge", old.awg.into(), item.awg.into(), "AWG"),
    ] {
        if prev != next {
            fields.insert(
                Value::from(key),
                if next == 0 {
                    Value::Null
                } else {
                    Value::from(next as u64)
                },
            );
            fields.insert(
                Value::from(format!("{key}_unit")),
                if next == 0 {
                    Value::Null
                } else {
                    Value::from(unit)
                },
            );
        }
    }
    fields
}
fn attributes(item: &Item, cores: usize, shield: bool, bundle: bool) -> Mapping {
    let mut map = production(&Item::default(), item);
    if cores > 0 {
        map.insert(Value::from("wirecount"), Value::from(cores as u64));
        if shield {
            map.insert(Value::from("shield"), Value::from(true));
        }
        if bundle {
            map.insert(Value::from("category"), Value::from("bundle"));
        }
    } else if let Some(def) = item.definition() {
        let pins = def
            .pins
            .iter()
            .enumerate()
            .filter(|(_, p)| p.shape != PinShape::MissingKey);
        map.insert(
            Value::from("pins"),
            Value::from(
                pins.clone()
                    .map(|(_, p)| pin_value(p.number))
                    .collect::<Vec<_>>(),
            ),
        );
        map.insert(
            Value::from("pinlabels"),
            Value::from(
                pins.map(|(i, _)| Value::from(def.profile(&item.profile).signals[i].name))
                    .collect::<Vec<_>>(),
            ),
        );
        map.insert(Value::from("type"), Value::from(def.short_name));
    } else {
        map.insert(
            Value::from("pincount"),
            Value::from(u64::from(item.pins.max(1))),
        );
        map.insert(
            Value::from("type"),
            Value::from(if item.splice {
                "Splice"
            } else if item.pins > 1 {
                "Custom"
            } else {
                "Terminal"
            }),
        );
    }
    map
}
pub fn next_name(h: &Harness, prefix: &str) -> String {
    (1..=257)
        .map(|i| format!("{prefix}{i}"))
        .find(|id| {
            !h.connectors.iter().any(|c| c.name == *id) && !h.cables.iter().any(|c| c.name == *id)
        })
        .unwrap_or_default()
}

impl Change {
    pub fn apply(self, editor: &Editable, source: &str, build: &Build) -> Result<String, String> {
        match self {
            Self::Native(edit) => editor.apply(source, edit),
            Self::Workshop(data) => {
                let mut updated = None;
                for (name, item) in &data.items {
                    let Some(old) = build.items.get(name) else {
                        continue;
                    };
                    let fields = production(old, item);
                    if !fields.is_empty() {
                        if updated.is_some() {
                            return Err(
                                "Apply production changes to one component at a time".into()
                            );
                        }
                        updated = Some(editor.production(source, name, fields)?);
                    }
                }
                data.store(updated.as_deref().unwrap_or(source))
            }
            Self::Batch(edits) => batch(source.to_owned(), edits),
            Self::Place {
                name,
                item,
                cores,
                shield,
                bundle,
            } => {
                let updated = editor.component(
                    source,
                    &name,
                    cores > 0,
                    Some(attributes(&item, cores, shield, bundle)),
                )?;
                let mut data = build.clone();
                data.items.insert(name, item);
                data.store(&updated)
            }
            Self::Remove { name, cable } => {
                let updated = editor.component(source, &name, cable, None)?;
                let mut data = build.clone();
                data.items.remove(&name);
                data.store(&updated)
            }
            Self::Jumper { from, to } => {
                if from == to || !matches!((from, to), (Endpoint::Pin { .. }, Endpoint::Pin { .. }))
                {
                    return Err("Choose two different pins".into());
                }
                let h = editor.harness();
                let updated = editor.component(
                    source,
                    &next_name(h, "W"),
                    true,
                    Some(attributes(&Item::default(), 1, false, false)),
                )?;
                let via = Endpoint::Cable {
                    cable: h.cables.len(),
                    conductor: Conductor::Wire(0),
                };
                batch(
                    updated,
                    vec![
                        Edit::Connect { from, to: via },
                        Edit::Connect { from: via, to },
                    ],
                )
            }
        }
    }
}

fn batch(mut source: String, edits: Vec<Edit>) -> Result<String, String> {
    if edits.len() > 64 {
        return Err("Select at most 64 terminations at a time".into());
    }
    for edit in edits {
        source = Editable::parse(&source)?.apply(&source, edit)?;
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::examples::example;
    #[test]
    fn dimensions_are_wireviz_attributes_and_follow_source_edits() {
        let s = example(0).replace(
            "length: 2",
            "length: 2 # customer length\n    supplier: Acme",
        );
        let e = Editable::parse(&s).unwrap();
        let b = Build::read(&s, &e).unwrap();
        let mut next = b.clone();
        let d = next.items.get_mut("W1").unwrap();
        d.awg = 24;
        d.mm = 3150;
        d.slack = 55;
        d.mpn = "0031".into();
        d.make = "Shop".into();
        let output = Change::Workshop(next.clone()).apply(&e, &s, &b).unwrap();
        assert!(plain(&output).contains("supplier: Acme") && output.contains("# customer length"));
        let e = Editable::parse(&output).unwrap();
        assert_eq!(Build::read(&output, &e).unwrap(), next);
        let edited = output.replace("3150", "1500");
        let b = Build::read(&edited, &Editable::parse(&edited).unwrap()).unwrap();
        assert_eq!(b.items["W1"].cut(), Some(1555));
        let mut reset = next.clone();
        *reset.items.get_mut("W1").unwrap() = Item::default();
        let cleared = Change::Workshop(reset.clone()).apply(&e, &output, &next);
        // If the YAML library would remove the attached comment the edit must fail closed.
        if let Ok(out) = cleared {
            assert!(out.contains("# customer length"));
            assert_eq!(
                Build::read(&out, &Editable::parse(&out).unwrap()).unwrap(),
                reset
            );
        }
    }
}

#[cfg(test)]
#[test]
fn each_library_part_can_start_an_editable_branch() {
    let source = crate::examples::example(4);
    let e = Editable::parse(&source).unwrap();
    let b = Build::read(&source, &e).unwrap();
    for def in crate::catalog::connectors() {
        let item = Item::physical(def, def.canonical_gender, def.profiles[0].id);
        let change = Change::Place {
            name: "J2".into(),
            item: item.clone(),
            cores: 0,
            shield: false,
            bundle: false,
        };
        let out = change
            .apply(&e, &source, &b)
            .unwrap_or_else(|err| panic!("{}: {err}", def.id));
        let parsed = Editable::parse(&out).unwrap();
        let c = &parsed.harness().connectors[1];
        assert!(c.used, "{}", def.id);
        assert!(
            c.pins.iter().all(|p| item.cavity(&p.id).is_some()),
            "{}",
            def.id
        );
    }
}
