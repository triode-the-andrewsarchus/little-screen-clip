//! Passive workflow diagrams. Only copy display names, node types, positions,
//! enabled flags and port indices. Node parameters, code, pinned outputs,
//! environments, credential references and arbitrary metadata stay private.
use super::*;
use serde_json::Value;

fn red_nodes(value: &Value) -> Option<&[Value]> {
    let nodes = value.get("flows").unwrap_or(value).as_array()?;
    nodes
        .iter()
        .any(|n| {
            n["id"].is_string()
                && n["type"].is_string()
                && n["x"].is_number()
                && n["y"].is_number()
                && n["wires"].is_array()
        })
        .then_some(nodes)
}

fn n8n_nodes(value: &Value) -> Option<&[Value]> {
    let nodes = value["nodes"].as_array()?;
    (value["connections"].is_object()
        && nodes.iter().any(|node| {
            node["name"].is_string()
                && node["type"].as_str().is_some_and(|t| t.contains('.'))
                && node["position"][0].is_number()
                && node["position"][1].is_number()
        }))
    .then_some(nodes)
}

fn n8n_batch(value: &Value) -> Option<&[Value]> {
    let docs = value
        .as_array()
        .map_or(std::slice::from_ref(value), Vec::as_slice);
    if docs.is_empty() || docs.len() > 256 {
        return None;
    }
    docs.iter()
        .all(|doc| n8n_nodes(doc).is_some())
        .then_some(docs)
}

pub(in crate::inspection) fn detect(value: &Value) -> bool {
    red_nodes(value).is_some() || n8n_batch(value).is_some()
}

pub(in crate::inspection) fn workflow(
    value: &Value,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let d = if let Some(nodes) = red_nodes(value) {
        red(nodes, cancel)?
    } else if let Some(batch) = n8n_batch(value) {
        let mut d = Diagram::new("n8n");
        for doc in batch {
            n8n(&mut d, doc, cancel)?;
        }
        d
    } else {
        return Err("Unrecognized workflow structure".into());
    };
    let mut report = d.finish()?;
    report.summary += " · parameters and credentials hidden";
    Ok(report)
}

fn display(label: &str) -> &str {
    if label.len() > 160 || label.contains("://") || label.contains(['@', '\n', '\r']) {
        return "Hidden label";
    }
    let lower = label.to_ascii_lowercase();
    if [
        "password",
        "token",
        "authorization",
        "api_key",
        "api-key",
        "api key",
        "apikey",
        "secret",
        "bearer ",
        "credential",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        return "Hidden label";
    }
    label
}

fn red(nodes: &[Value], cancel: &AtomicBool) -> Result<Diagram, String> {
    let mut d = Diagram::new("Node-RED");
    let mut titles = HashMap::new();
    for tab in nodes
        .iter()
        .filter(|v| matches!(v["type"].as_str(), Some("tab" | "subflow")))
    {
        if let Some(id) = tab["id"].as_str() {
            titles.insert(
                id,
                display(
                    tab["label"]
                        .as_str()
                        .or(tab["name"].as_str())
                        .unwrap_or("Flow"),
                ),
            );
        }
    }
    // Selection exports can omit tab definitions. Group by z regardless.
    let mut sheets = HashMap::new();
    let mut visible = vec![];
    for n in nodes {
        if cancel.load(Ordering::Relaxed) {
            return Err("Workflow cancelled".into());
        }
        let (Some(x), Some(y)) = (n["x"].as_f64(), n["y"].as_f64()) else {
            continue;
        };
        let z = n["z"].as_str().unwrap_or_default();
        d.sheet = match sheets.get(z) {
            Some(&sheet) => sheet,
            None => {
                let i = d.sheet(titles.get(z).copied().unwrap_or("Flow"))?;
                sheets.insert(z, i);
                i
            }
        };
        let id = n["id"].as_str().ok_or("Missing Node-RED node ID")?;
        let i = add(&mut d, id, n, [x as f32, y as f32])?;
        d.graph.nodes[i].ports[1] = array(&n["wires"]).len().min(4096) as u16;
        visible.push((i, n));
    }
    for (i, n) in visible {
        if let Some(id) = n["type"].as_str().and_then(|s| s.strip_prefix("subflow:")) {
            d.graph.nodes[i].target = sheets.get(id).copied();
        }
        connect(&mut d, i, &n["wires"], None)?;
    }
    Ok(d)
}

fn n8n(d: &mut Diagram, value: &Value, cancel: &AtomicBool) -> Result<(), String> {
    d.ids.clear();
    d.sheet(display(value["name"].as_str().unwrap_or("Workflow")))?;
    for node in array(&value["nodes"]) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Workflow cancelled".into());
        }
        let key = node["name"].as_str().ok_or("Missing n8n node name")?;
        let pos = &node["position"];
        let coord = |i: usize| {
            pos[i]
                .as_f64()
                .ok_or("Invalid n8n position")
                .map(|v| v as f32)
        };
        add(d, key, node, [coord(0)?, coord(1)?])?;
    }
    let mut ports = Ports::default();
    for (name, output) in value["connections"].as_object().ok_or("No connections")? {
        let Some(&a) = d.ids.get(name) else {
            d.report.limited = true;
            continue;
        };
        for (kind, sockets) in output.as_object().ok_or("Invalid output group")? {
            connect(d, a, sockets, Some((kind, &mut ports)))?;
        }
    }
    Ok(())
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn add(d: &mut Diagram, key: &str, node: &Value, pos: [f32; 2]) -> Result<usize, String> {
    let kind = display(node["type"].as_str().ok_or("Missing workflow node type")?);
    let title = display(
        node["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(kind),
    );
    let status = if node["disabled"] == true || node["d"] == true {
        "Disabled"
    } else {
        "Enabled"
    };
    let detail = format!(
        "{} · {status}\nSaved position {}, {}",
        d.graph.sheets[d.sheet], pos[0], pos[1]
    );
    let i = d.node(title, kind, &detail, None, Some(pos))?;
    d.graph.nodes[i].size = Some([118., 36.]);
    if d.ids.insert(key.into(), i).is_some() {
        return Err("Duplicate workflow node".into());
    }
    Ok(i)
}

// n8n numbers each kind of socket independently. Allocate a distinct
// visible jack for each (kind, index) on the corresponding side of a node.
type SocketSlots<'a> = HashMap<(&'a str, usize), usize>;
#[derive(Default)]
struct Ports<'a> {
    slots: HashMap<(usize, bool), SocketSlots<'a>>,
}
impl<'a> Ports<'a> {
    fn slot(
        &mut self,
        node: usize,
        output: bool,
        kind: &'a str,
        index: usize,
    ) -> Result<usize, String> {
        if index >= 4096 || kind.len() > 128 {
            return Err("Invalid n8n socket".into());
        }
        let ports = self.slots.entry((node, output)).or_default();
        let next = ports.len();
        Ok(*ports.entry((kind, index)).or_insert(next))
    }
}

fn connect<'a>(
    d: &mut Diagram,
    a: usize,
    outputs: &'a Value,
    mut typed: Option<(&'a str, &mut Ports<'a>)>,
) -> Result<(), String> {
    for (out, group) in array(outputs).iter().enumerate() {
        for endpoint in array(group) {
            let name = endpoint
                .as_str()
                .or(endpoint["node"].as_str())
                .ok_or("Malformed destination")?;
            if let Some(&b) = d.ids.get(name) {
                let input = endpoint["index"].as_u64().unwrap_or(0);
                let input = input.try_into().map_err(|_| "Invalid socket index")?;
                if let Some((from, ports)) = &mut typed {
                    let to = endpoint["type"].as_str().unwrap_or(from);
                    let slots = [
                        ports.slot(a, true, from, out)?,
                        ports.slot(b, false, to, input)?,
                    ];
                    d.wire(
                        a,
                        slots,
                        b,
                        [
                            format!("{} {out}", display(from)),
                            format!("{} {input}", display(to)),
                        ],
                    )?;
                } else {
                    d.cable(a, out, b, input)?;
                }
            } else {
                d.report.limited = true;
            }
        }
    }
    Ok(())
}
