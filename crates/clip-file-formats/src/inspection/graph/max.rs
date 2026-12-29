//! Max IDs are local to one patcher. Resolve patchlines before entering any
//! embedded patcher so siblings may reuse the same IDs.
use super::*;
use serde_json::Value;

pub(in crate::inspection) fn patcher(doc: &Value, cancel: &AtomicBool) -> Result<Report, String> {
    let mut d = Diagram::new("Max/MSP");
    sheet(&mut d, &doc["patcher"], "Patcher", cancel)?;
    d.finish()
}

fn sheet(
    d: &mut Diagram,
    patch: &Value,
    title: &str,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let index = d.sheet(title)?;
    let mut ids = HashMap::new();
    let mut children = Vec::new();
    for item in patch["boxes"].as_array().ok_or("Missing Max boxes")? {
        if cancel.load(Ordering::Relaxed) {
            return Err("Patch cancelled".into());
        }
        let b = &item["box"];
        let id = b["id"].as_str().ok_or("Missing Max object id")?;
        let i = add(d, b)?;
        if ids.insert(id, i).is_some() {
            return Err("Duplicate Max object id".into());
        }
        if b["patcher"].is_object() {
            children.push((i, &b["patcher"]));
        }
    }
    for item in patch["lines"].as_array().into_iter().flatten() {
        let line = &item["patchline"];
        let (a, out) = endpoint(&line["source"], &ids)?;
        let (b, input) = endpoint(&line["destination"], &ids)?;
        d.cable(a, out, b, input)?;
    }
    for (i, sub) in children {
        let label = d.report.rows[i].name.clone();
        let target = sheet(d, sub, &label, cancel)?;
        d.graph.nodes[i].target = Some(target);
    }
    Ok(index)
}

fn add(d: &mut Diagram, b: &Value) -> Result<usize, String> {
    let kind = b["maxclass"].as_str().ok_or("Missing Max class")?;
    let label = b["text"].as_str().unwrap_or(kind);
    let rect = b.get("patching_rect").unwrap_or(&b["presentation_rect"]);
    let coord = |i: usize| {
        rect[i]
            .as_f64()
            .ok_or("Invalid Max rectangle")
            .map(|v| v as f32)
    };
    let (w, h) = (coord(2)?.clamp(1., 1e5), coord(3)?.clamp(1., 1e5));
    let center = [coord(0)? + w * 0.5, coord(1)? + h * 0.5];
    let ports =
        ["numinlets", "numoutlets"].map(|k| b[k].as_u64().unwrap_or_default().min(4096) as u16);
    let mut detail = format!(
        "{}\n{} inlets · {} outlets\n{} × {} at {}, {}",
        d.graph.sheets[d.sheet],
        ports[0],
        ports[1],
        w,
        h,
        coord(0)?,
        coord(1)?
    );
    for (i, ty) in b["outlettype"]
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .enumerate()
    {
        if let Some(ty) = ty.as_str().filter(|s| !s.is_empty()) {
            detail += &format!("\nOutlet {i} · {ty}");
        }
    }
    let i = d.node(label, kind, &detail, None, Some(center))?;
    d.graph.nodes[i].size = Some([w, h]);
    d.graph.nodes[i].ports = ports;
    Ok(i)
}

fn endpoint(value: &Value, ids: &HashMap<&str, usize>) -> Result<(usize, usize), String> {
    let id = value[0]
        .as_str()
        .and_then(|s| ids.get(s))
        .ok_or("Unresolved Max cable")?;
    let port = value[1]
        .as_u64()
        .filter(|i| *i < 4096)
        .ok_or("Invalid Max port")?;
    Ok((*id, port as usize))
}
