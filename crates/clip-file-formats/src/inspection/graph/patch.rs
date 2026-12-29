use super::*;
#[derive(Default)]
struct Patch {
    sheet: usize,
    nodes: Vec<usize>,
    connections: Vec<[usize; 4]>,
}
impl Patch {
    fn new(diagram: &mut Diagram, spec: &str) -> Result<Self, String> {
        let name = spec
            .trim_end_matches(';')
            .split_whitespace()
            .nth(4)
            .filter(|s| s.parse::<i32>().is_err())
            .unwrap_or("Patch");
        Ok(Self {
            sheet: diagram.sheet(name)?,
            ..Default::default()
        })
    }
    fn cable(&mut self, s: &str) -> Result<(), String> {
        let values = s
            .trim_end_matches(';')
            .split_whitespace()
            .take(5)
            .map(str::parse::<usize>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        if self.connections.len() >= 50000 {
            return Err("Too many cables".into());
        }
        self.connections
            .push(values.try_into().map_err(|_| "Invalid cable")?);
        Ok(())
    }
    fn restore(self, d: &mut Diagram, stack: &mut Vec<Patch>) -> Result<Self, String> {
        self.connect(d)?;
        let parent = stack.pop().ok_or("Unbalanced subpatch")?;
        d.sheet = parent.sheet;
        Ok(parent)
    }
    fn connect(self, d: &mut Diagram) -> Result<(), String> {
        for [from, out, to, input] in self.connections {
            let (Some(&a), Some(&b)) = (self.nodes.get(from), self.nodes.get(to)) else {
                return Err("Invalid patch cable".into());
            };
            d.edge(a, b)?;
            let detail = &mut d.report.rows[a].detail;
            if detail.len() < 4096 {
                let link = format!("\nOutlet {out} → #{} inlet {input}", b + 1);
                d.report.text_bytes += link.len();
                detail.push_str(&link);
            }
        }
        Ok(())
    }
}
pub(super) fn read(text: &str) -> Result<Report, String> {
    let mut d = Diagram::new("Pure Data");
    let mut stack = Vec::new();
    let mut lines = text.lines().map(str::trim).filter(|s| !s.is_empty());
    let first = lines
        .next()
        .and_then(|s| s.strip_prefix("#N canvas "))
        .ok_or("Missing Pure Data canvas")?;
    let mut patch = Patch::new(&mut d, first)?;
    for line in lines {
        if let Some(spec) = line.strip_prefix("#N canvas ") {
            stack.push(patch);
            patch = Patch::new(&mut d, spec)?;
        } else if let Some(s) = line.strip_prefix("#X connect ") {
            patch.cable(s)?;
        } else if let Some(s) = line.strip_prefix("#X ") {
            let mut link = None;
            if s.starts_with("restore ") {
                link = Some(patch.sheet);
                patch = patch.restore(&mut d, &mut stack)?;
            }
            if let Some(i) = object(&mut d, s, link)? {
                patch.nodes.push(i);
            }
        }
    }
    if !stack.is_empty() {
        return Err("Invalid patch header or nesting".into());
    }
    patch.connect(&mut d)?;
    d.finish()
}
fn object(d: &mut Diagram, line: &str, link: Option<usize>) -> Result<Option<usize>, String> {
    let mut fields = line.trim_end_matches(';').splitn(4, ' ');
    let kind = fields.next().unwrap_or_default();
    if !matches!(
        kind,
        "obj" | "restore" | "msg" | "floatatom" | "symbolatom" | "listbox" | "text" | "array"
    ) {
        return Ok(None);
    }
    let coord = |s: Option<&str>| s?.parse::<f32>().ok();
    let (Some(x), Some(y)) = (coord(fields.next()), coord(fields.next())) else {
        return Ok(None);
    };
    let text = fields.next().unwrap_or(kind);
    let i = d.node(text, kind, line, None, Some([x, y]))?;
    d.graph.nodes[i].target = link;
    Ok(Some(i))
}
#[test]
fn patches_resolve_local_wires() {
    let report=read("#N canvas 0 0 500 300 10;\n#X obj 4 8 inlet;\n#N canvas 0 0 20 20 sub 0;\n#X obj 1 2 outlet;\n#X restore 8 100 pd sub;\n#X connect 0 0 1 0;").unwrap();
    let Visual::Graph(g) = report.visual else {
        panic!()
    };
    assert_eq!(g.edges, [(0, 2)]);
    assert_eq!(g.nodes[2].target, Some(1));
}
