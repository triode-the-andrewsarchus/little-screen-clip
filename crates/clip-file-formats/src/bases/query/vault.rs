//! Resolve references against the already admitted files only. No expression
//! can turn a user-provided string into a filesystem or network read.
use super::{dates, notes::Note, value::Link, *};
use std::{collections::HashMap, rc::Rc};

#[derive(Default)]
struct File {
    path: Rc<str>,
    fields: BTreeMap<String, V>,
    properties: V,
    backlinks: Vec<V>,
}

#[derive(Default)]
pub(super) struct Vault {
    files: Vec<File>,
    paths: HashMap<String, Option<usize>>,
    names: HashMap<String, Option<usize>>,
    pub origin: Option<usize>,
}

impl Vault {
    pub fn new(notes: Vec<Note>, origin: &str) -> Result<Self, String> {
        let mut vault = Self::default();
        for (id, note) in notes.iter().enumerate() {
            let path = note.file["path"].as_str().ok_or("Missing file path")?;
            if path == origin {
                vault.origin = Some(id)
            }
            let name = note.file["name"].as_str().unwrap_or(path);
            // A duplicate basename must never hide an exact path.
            for (index, key) in [(&mut vault.paths, path), (&mut vault.names, name)] {
                index
                    .entry(canonical(key))
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(id));
            }
            vault.files.push(File {
                path: Rc::from(path),
                ..File::default()
            });
        }
        for (id, note) in notes.into_iter().enumerate() {
            vault.add(id, note)?;
        }
        for file in &mut vault.files {
            file.fields.insert(
                "backlinks".into(),
                V::list(std::mem::take(&mut file.backlinks)),
            );
        }
        Ok(vault)
    }
    pub fn len(&self) -> usize {
        self.files.len()
    }
    pub fn file(&self, id: usize) -> V {
        V::File(id, self.files[id].path.clone())
    }
    pub fn properties(&self, id: usize) -> V {
        self.files[id].properties.clone()
    }
    pub fn prop(&self, id: usize, key: &str) -> V {
        let V::Obj(map) = &self.files[id].properties else {
            return V::Null;
        };
        map.get(key).cloned().unwrap_or_default()
    }
    pub fn field(&self, id: usize, key: &str) -> Result<V, String> {
        match key {
            "properties" => Ok(self.properties(id)),
            "file" => Ok(self.file(id)),
            "mtime" | "ctime" => Ok(self.files[id].fields.get(key).cloned().unwrap_or_default()),
            _ => self.files[id]
                .fields
                .get(key)
                .cloned()
                .ok_or_else(|| format!("Unknown file property {key}")),
        }
    }
    fn add(&mut self, id: usize, mut note: Note) -> Result<(), String> {
        let mut fields = BTreeMap::new();
        for key in ["links", "embeds"] {
            let links = note.file.remove(key).unwrap_or_default();
            let mut items = Vec::new();
            for path in links
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let link = self.link(Some(id), path, None);
                if let Some(to) = link.id() {
                    let back = self.file(id);
                    if self.files[to].backlinks.last().and_then(V::id) != Some(id) {
                        self.files[to].backlinks.push(back);
                    }
                }
                items.push(link);
            }
            fields.insert(key.into(), V::list(items));
        }
        fields.insert("tags".into(), V::list(Vec::new()));
        for (k, v) in note.file {
            let typed = if matches!(k.as_str(), "mtime" | "ctime") {
                v.as_str()
                    .and_then(dates::parse)
                    .map(V::Date)
                    .unwrap_or_default()
            } else {
                self.typed(id, &v, false)
            };
            fields.insert(k, typed);
        }
        let props = self.typed(id, &Value::Object(note.properties), true);
        if props.cost()? > MAX_VALUE {
            return Err("Note properties exceed query limits".into());
        }
        let file = &mut self.files[id];
        file.fields = fields;
        file.properties = props;
        Ok(())
    }
    fn typed(&self, origin: usize, v: &Value, rich: bool) -> V {
        match v {
            Value::Null => V::Null,
            Value::Bool(b) => V::Bool(*b),
            Value::Number(n) => n.as_f64().map(V::Num).unwrap_or_default(),
            Value::String(s) if rich && s.starts_with("[[") && s.ends_with("]]") => {
                self.link(Some(origin), s, None)
            }
            Value::String(s) if rich && s.as_bytes().get(4) == Some(&b'-') => dates::parse(s)
                .map(V::Date)
                .unwrap_or_else(|| V::text(s.as_str())),
            Value::String(s) => V::text(s.as_str()),
            Value::Array(a) => V::list(a.iter().map(|v| self.typed(origin, v, rich)).collect()),
            Value::Object(o) => V::Obj(Rc::new(
                o.iter()
                    .map(|(k, v)| (k.clone(), self.typed(origin, v, rich)))
                    .collect(),
            )),
        }
    }

    fn resolve(&self, origin: Option<usize>, path: &str) -> Option<usize> {
        let path = path.split('#').next()?.trim();
        if path.is_empty() {
            return origin;
        }
        let key = canonical(path);
        if let Some(id) = origin {
            let parent = self.files[id].path.rsplit_once('/').map_or("", |(p, _)| p);
            // Normalize relative Markdown links within the index. Attempts to
            // leave the snapshot root resolve to null.
            let mut parts: Vec<_> = parent.split('/').filter(|s| !s.is_empty()).collect();
            for part in key.split('/') {
                match part {
                    "." => continue,
                    ".." => {
                        parts.pop()?;
                    }
                    "" => parts.clear(),
                    name => parts.push(name),
                }
            }
            if let Some(entry) = self.paths.get(&parts.join("/").to_lowercase()) {
                return *entry;
            }
        }
        self.paths
            .get(&key)
            .or_else(|| self.names.get(&key))
            .copied()
            .flatten()
    }
    pub fn link(&self, origin: Option<usize>, path: &str, label: Option<String>) -> V {
        let raw = path
            .trim()
            .strip_prefix("[[")
            .and_then(|s| s.strip_suffix("]]"))
            .unwrap_or(path);
        let (target, alias) = raw.split_once('|').unwrap_or((raw, raw));
        let target = target.trim();
        let url = target.contains("://") || target.starts_with("mailto:");
        let link = Link {
            target: target.into(),
            label: label.map(Rc::from).unwrap_or_else(|| Rc::from(alias)),
            file: if url {
                None
            } else {
                self.resolve(origin, target)
            },
        };
        if url { V::Url(link) } else { V::Link(link) }
    }
    pub fn lookup(&self, origin: Option<usize>, v: &V) -> V {
        let id = match v {
            V::Text(s) => self.link(origin, s, None).id(),
            _ => v.id(),
        };
        id.map(|id| self.file(id)).unwrap_or_default()
    }
    pub fn method(&self, id: usize, name: &str, args: &[V]) -> Result<V, String> {
        let file = &self.files[id];
        match (name, args) {
            ("asLink", [] | [_]) => Ok(self.link(None, &file.path, args.first().map(V::string))),
            ("hasLink", [target]) => {
                let other = if let V::Text(s) = target {
                    self.link(Some(id), s, None)
                } else {
                    target.clone()
                };
                Ok(V::Bool(["links", "embeds"].iter().any(
                    |k| matches!(&file.fields[*k],V::List(a) if a.iter().any(|v|v.same(&other))),
                )))
            }
            ("hasProperty", [prop]) => Ok(V::Bool(
                matches!(&file.properties,V::Obj(o) if o.contains_key(&prop.string())),
            )),
            ("hasTag", [_, ..]) => Ok(V::Bool(has_tag(&file.fields["tags"], args))),
            ("inFolder", [name]) => {
                let name = name.string();
                let name = name.trim_matches('/');
                let folder = file.fields["folder"].string();
                Ok(V::Bool(
                    name.is_empty()
                        || folder == name
                        || folder
                            .strip_prefix(name)
                            .is_some_and(|rest| rest.starts_with('/')),
                ))
            }
            _ => Err(format!(
                "Unknown file method or invalid arguments for {name}()"
            )),
        }
    }
}

fn canonical(text: &str) -> String {
    let lower = text.to_lowercase();
    lower.strip_suffix(".md").unwrap_or(&lower).to_string()
}

fn has_tag(tags: &V, expected: &[V]) -> bool {
    let V::List(tags) = tags else { return false };
    expected.iter().any(|name| {
        let name = name.string().trim_start_matches('#').to_lowercase();
        tags.iter().any(|tag| {
            let tag = tag.string().trim_start_matches('#').to_lowercase();
            tag == name
                || tag
                    .strip_prefix(&name)
                    .is_some_and(|tail| tail.starts_with('/'))
        })
    })
}
