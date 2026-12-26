//! Editable starting points and lossless terminal migration from saved quick cables.
use crate::{
    catalog::find_connector,
    model::{CableProject, Gender, PinShape, WireColor},
    project::{Build, Item},
};
use serde_json::{Value, json};

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "XLR microphone",
        include_str!("../../../docs/examples/diagrams/mic.wireviz"),
    ),
    (
        "TRS insert",
        include_str!("../../../docs/examples/diagrams/insert.wireviz"),
    ),
    (
        "Sensor loom",
        include_str!("../../../docs/examples/diagrams/sensors.wireviz"),
    ),
    (
        "Peripheral power",
        include_str!("../../../docs/examples/diagrams/power.wireviz"),
    ),
    (
        "New terminal",
        "connectors:\n  J1: {pincount: 1}\ncables: {}\nconnections:\n  - [J1]\n",
    ),
];

pub fn example(index: usize) -> String {
    let (title, source) = EXAMPLES[index];
    let mut build = Build {
        title: title.into(),
        ..Default::default()
    };
    let mut bind = |name: &str, id: &str, gender, profile: &str| {
        build.items.insert(
            name.into(),
            Item::physical(find_connector(id).unwrap(), gender, profile),
        );
    };
    use Gender::*;
    match index {
        0 => {
            bind("J1", "xlr_3", Receptacle, "aes14");
            bind("J2", "xlr_3", Plug, "aes14");
        }
        1 => {
            bind("MIX", "trs", Plug, "insert");
            bind("SEND", "ts", Plug, "mono");
            bind("RETURN", "ts", Plug, "mono");
        }
        2 => {
            for name in ["S1", "S2"] {
                build.items.insert(
                    name.into(),
                    Item {
                        splice: true,
                        ..Default::default()
                    },
                );
            }
        }
        _ => {}
    }
    build.store(source).expect("bounded sample")
}

fn code(color: WireColor) -> &'static str {
    use WireColor::*;
    match color {
        Black => "BK",
        Red => "RD",
        White => "WH",
        Green => "GN",
        Blue => "BU",
        Yellow => "YE",
        Orange => "OG",
        Brown => "BN",
        Purple => "VT",
        Gray => "GY",
        Cyan => "TQ",
        Shield => "SL",
    }
}
fn id(n: &str) -> Value {
    n.parse::<i64>()
        .ok()
        .filter(|v| v.to_string() == n)
        .map_or_else(|| json!(n), Value::from)
}

/// A legacy shield flag says nothing about which ends are bonded. Keep it
/// as a construction note and never infer an extra circuit from it.
pub fn from_quick(project: &CableProject) -> Result<String, String> {
    if !project.valid() {
        return Err("Invalid quick cable".into());
    }
    let mut build = Build {
        title: project.name.clone(),
        ..Default::default()
    };
    let mut source = String::from("connectors:\n");
    let mut sets = vec![];
    for (i, end) in project.ends.iter().enumerate() {
        let name = format!("J{}", i + 1);
        let def = find_connector(&end.connector_id).unwrap();
        let pins = def
            .pins
            .iter()
            .enumerate()
            .filter(|(_, p)| p.shape != PinShape::MissingKey);
        let profile = def.profile(&end.profile_id);
        let data = json!({"type":def.short_name,"notes":end.label,"pins":pins.clone().map(|(_,p)|id(p.number)).collect::<Vec<_>>(),"pinlabels":pins.map(|(i,_)|profile.signals[i].name).collect::<Vec<_>>()});
        source.push_str(&format!("  {name}: {data}\n"));
        build.items.insert(
            name.clone(),
            Item::physical(def, end.gender, &end.profile_id),
        );
        sets.push(json!([name]));
    }
    if !project.wires.is_empty() {
        source.push_str("cables:\n");
    }
    for (i, w) in project.wires.iter().enumerate() {
        let name = format!("W{}", i + 1);
        let data = json!({"wirecount":1,"colors":[code(w.color)],"wirelabels":[w.label]});
        source.push_str(&format!("  {name}: {data}\n"));
        let end = |p: crate::model::PinRef| json!({format!("J{}",p.end+1):id(project.contact(p).unwrap().number)});
        sets.push(json!([end(w.from),{(name.clone()):1},end(w.to)]));
        if w.shielded {
            build.items.insert(
                name,
                Item {
                    note: "Legacy shield flag. Confirm shield terminations.".into(),
                    ..Default::default()
                },
            );
        }
    }
    source.push_str("connections:\n");
    for set in sets {
        source.push_str(&format!("  - {set}\n"));
    }
    let result = build.store(&source)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wireviz::edits::Editable;
    use crate::{catalog::cable_presets, project::Change, wireviz::Endpoint};
    #[test]
    fn quick_cables_preserve_all_terminations() {
        for p in cable_presets() {
            let doc = from_quick(p).unwrap();
            assert_eq!(
                Editable::parse(&doc).unwrap().harness().links.len(),
                p.wires.len() * 2
            );
        }
    }
    #[test]
    fn edit_examples_without_losing_the_source() {
        for i in 0..EXAMPLES.len() {
            let src = example(i);
            let editor = Editable::parse(&src).unwrap();
            let build = Build::read(&src, &editor).unwrap();
            let add = Change::Place {
                name: "J9".into(),
                item: Item::physical(find_connector("jst_ph2").unwrap(), Gender::Plug, "generic"),
                cores: 0,
                shield: false,
                bundle: false,
            };
            let out = add.apply(&editor, &src, &build).unwrap();
            let edited = Editable::parse(&out).unwrap();
            assert_eq!(editor.harness().links, edited.harness().links);
            let deleted = edited.component(&out, "J9", false, None).unwrap();
            assert_eq!(
                Editable::parse(&deleted).unwrap().harness(),
                editor.harness()
            );
            if i < 4 {
                let jumper = Change::Jumper {
                    from: Endpoint::Pin {
                        connector: 0,
                        pin: 0,
                    },
                    to: Endpoint::Pin {
                        connector: 1,
                        pin: 0,
                    },
                };
                let output = jumper.apply(&editor, &src, &build).unwrap();
                assert_eq!(
                    Editable::parse(&output).unwrap().harness().links.len(),
                    editor.harness().links.len() + 2
                );
            }
        }
    }
}
