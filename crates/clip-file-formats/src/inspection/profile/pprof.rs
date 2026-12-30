use super::{stacks::Samples, wire::Message, *};

struct Symbols {
    text: Vec<Arc<str>>,
    functions: BTreeMap<u64, Arc<str>>,
    locations: BTreeMap<u64, Vec<Arc<str>>>,
}
impl Symbols {
    fn get(&self, id: Option<u64>) -> Result<Arc<str>> {
        self.text
            .get(id.unwrap_or(0) as usize)
            .cloned()
            .ok_or_else(|| "Invalid pprof string index".into())
    }
    fn load(doc: &Message<'_>, token: &AtomicBool) -> Result<Self> {
        let text = doc
            .all(6)
            .map(|s| {
                std::str::from_utf8(s)
                    .map(label)
                    .map_err(|_| "Invalid pprof text")
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if text.first().is_none_or(|s| !s.is_empty()) {
            return Err("Missing pprof string table".into());
        }
        let mut symbols = Self {
            text,
            functions: BTreeMap::new(),
            locations: BTreeMap::new(),
        };
        for data in doc.all(5) {
            check(token)?;
            symbols.function(data)?;
        }
        for data in doc.all(4) {
            check(token)?;
            symbols.location(data)?;
        }
        Ok(symbols)
    }
    fn function(&mut self, data: &[u8]) -> Result<()> {
        let f = Message::parse(data)?;
        let id = f.num(1).ok_or("Missing pprof function ID")?;
        let name = self.get(f.num(2).or_else(|| f.num(3)))?;
        if id == 0 || self.functions.insert(id, name).is_some() {
            return Err("Invalid pprof function ID".into());
        }
        Ok(())
    }
    fn location(&mut self, data: &[u8]) -> Result<()> {
        let loc = Message::parse(data)?;
        let id = loc.num(1).ok_or("Missing pprof location ID")?;
        let frames = self.frames(&loc)?;
        if id == 0 || self.locations.insert(id, frames).is_some() {
            return Err("Invalid pprof location ID".into());
        }
        Ok(())
    }
    fn frames(&self, loc: &Message<'_>) -> Result<Vec<Arc<str>>> {
        let mut out = vec![];
        for line in loc.all(4) {
            if out.len() == 128 {
                return Err("pprof inline depth limit".into());
            }
            let id = Message::parse(line)?.num(1).unwrap_or(0);
            if let Some(name) = self.functions.get(&id) {
                out.push(name.clone());
            }
        }
        if out.is_empty() {
            out.push(format!("0x{:x}", loc.num(3).unwrap_or(0)).into());
        }
        Ok(out)
    }
    fn metrics(&self, doc: &Message<'_>) -> Result<(Vec<Metric>, usize)> {
        let mut metrics = vec![];
        let mut primary = None;
        for bytes in doc.all(1) {
            if metrics.len() == 12 {
                return Err("Too many pprof metrics".into());
            }
            let metric = Message::parse(bytes)?;
            let name = self.get(metric.num(1))?;
            let unit = self.get(metric.num(2))?;
            if doc.num(14).is_some() && doc.num(14) == metric.num(1) {
                primary = Some(metrics.len());
            }
            metrics.push(Metric::new(&name, &unit, true));
        }
        let last = metrics
            .len()
            .checked_sub(1)
            .ok_or("Missing pprof sample types")?;
        Ok((metrics, primary.unwrap_or(last)))
    }
}
pub(super) fn parse(data: &[u8], token: &AtomicBool) -> Result<Report> {
    let doc = Message::parse(data)?;
    let symbols = Symbols::load(&doc, token)?;
    let (metrics, primary) = symbols.metrics(&doc)?;
    let mut samples = Samples::new(metrics, primary);
    let mut stack = Vec::new();
    for (i, bytes) in doc.all(2).enumerate() {
        check(token)?;
        if i >= EVENTS {
            samples.partial = true;
            break;
        }
        let s = Message::parse(bytes)?;
        let weights: Vec<_> = s
            .list(2, 12)?
            .into_iter()
            .map(|v| v as i64 as f64)
            .collect();
        stack.clear();
        for id in s.list(1, 1024)? {
            let names = symbols.locations.get(&id).ok_or("Unknown pprof location")?;
            stack.extend(names.iter().cloned());
            if stack.len() > 1024 {
                return Err("pprof stack too deep".into());
            }
        }
        if stack.is_empty() {
            stack.push(Arc::from("[no stack]"));
        }
        samples.record(&stack, &weights)?;
    }
    let mut doc = samples.finish("pprof");
    doc.row(
        "Locations",
        symbols.locations.len().to_string(),
        format!(
            "{} function definitions · frame width is sample weight",
            symbols.functions.len()
        ),
    );
    Ok(doc)
}
