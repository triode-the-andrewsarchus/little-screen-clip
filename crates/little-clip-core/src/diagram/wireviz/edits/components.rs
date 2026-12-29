//! Add or remove an isolated component without regenerating authored paths.
use super::*;

impl Editable {
    /// Literal attributes for a single component. Unknown or structured values
    /// stay in the YAML even if the inspector cannot display them.
    pub fn attributes(&self, name: &str) -> Option<&Mapping> {
        let root = self.attributes.as_mapping()?;
        ["connectors", "cables"].into_iter().find_map(|section| {
            root.get_str(section)?
                .as_mapping()?
                .get_str(name)?
                .as_mapping()
        })
    }

    /// An insertion includes a singleton so every new component can be wired.
    /// Removing a component requires disconnecting it first.
    pub fn component(
        &self,
        current: &str,
        name: &str,
        cable: bool,
        insert: Option<Mapping>,
    ) -> Result<String, String> {
        if current != self.source {
            return Err("The harness changed during editing".into());
        }
        let mut plan = Plan::new(self.attributes.clone());
        let section = if cable { "cables" } else { "connectors" };
        match insert {
            Some(attrs) => {
                if self.attributes(name).is_some()
                    || name.len() > 64
                    || name.is_empty()
                    || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err(
                        "Use an unused designator with letters, digits and underscores".into(),
                    );
                }
                plan.place(section, name, attrs)?;
            }
            None => plan.drop_isolated(section, name)?,
        }
        self.finish_components(current, plan)
    }

    /// Write scalar production fields without replacing a component mapping
    /// or flattening per-core lists in imported documents.
    pub fn production(&self, current: &str, name: &str, fields: Mapping) -> Result<String, String> {
        if current != self.source {
            return Err("The harness changed during editing".into());
        }
        let section = if self.harness.cables.iter().any(|c| c.name == name) {
            "cables"
        } else {
            "connectors"
        };
        let mut plan = Plan::new(self.attributes.clone());
        let attrs = component_mut(&mut plan.value, section, name)?;
        for (key, value) in fields.iter() {
            let field = key.as_str().ok_or("Expected field name")?;
            if !matches!(
                field,
                "length" | "length_unit" | "gauge" | "gauge_unit" | "manufacturer" | "mpn"
            ) {
                return Err("Unsupported production field".into());
            }
            let old = attrs.get_str(field);
            if old
                .into_iter()
                .chain([value])
                .any(|v| v.as_sequence().is_some() || v.as_mapping().is_some())
            {
                return Err(format!("Edit structured {field} in source"));
            }
            let path = format!("/{section}/{}/{field}", token(name));
            if matches!(value, Value::Null) {
                if attrs.remove(key).is_some() {
                    plan.changes.record(PatchOp::remove(path), 0)?;
                }
            } else {
                plan.changes.push(path, value.clone(), old.is_none())?;
                attrs.insert(key.clone(), value.clone());
            }
        }
        self.finish_components(current, plan)
    }
    fn finish_components(&self, current: &str, plan: Plan) -> Result<String, String> {
        let expected = model(&plan.value)?;
        let (mut yaml, _) = document(current)?;
        if yaml.to_string() != current {
            return Err("Edit this YAML in Source to preserve its formatting".into());
        }
        let comments = wiring::comments(&yaml)?;
        yaml.apply_patch(&Patch::new(plan.changes.ops))
            .map_err(|e| e.to_string())?;
        let output = yaml.to_string();
        let (_, value) = document(&output)?;
        if value != plan.value || model(&value)? != expected || comments != wiring::comments(&yaml)?
        {
            return Err(
                "This change would affect other source data or comments. Edit the source instead."
                    .into(),
            );
        }
        Ok(output)
    }
}

impl Plan {
    fn place(&mut self, section: &str, name: &str, attrs: Mapping) -> Result<(), String> {
        let root = self
            .value
            .as_mapping_mut()
            .ok_or("Expected a component map")?;
        let key = Value::from(section);
        if root.get_str(section).is_none() {
            let empty = Value::from(Mapping::new());
            root.insert(key.clone(), empty.clone());
            self.changes.push(format!("/{section}"), empty, true)?;
        }
        let map = root
            .get_mut(&key)
            .and_then(Value::as_mapping_mut)
            .ok_or("Missing component group")?;
        let data = Value::from(attrs);
        map.insert(Value::from(name), data.clone());
        self.changes
            .push(format!("/{section}/{}", token(name)), data, true)?;
        wiring::append(self, vec![Value::from(name)])
    }

    fn drop_isolated(&mut self, section: &str, name: &str) -> Result<(), String> {
        let root = self
            .value
            .as_mapping_mut()
            .ok_or("Expected a component map")?;
        let old = root
            .get_mut(&Value::from(section))
            .and_then(Value::as_mapping_mut)
            .and_then(|map| map.remove(&Value::from(name)))
            .ok_or("Unknown component")?;
        if old
            .as_mapping()
            .is_some_and(|a| a.get_str("loops").is_some())
        {
            return Err("Remove loops in Source first".into());
        }
        let sets = root
            .get_mut(&Value::from("connections"))
            .and_then(Value::as_sequence_mut)
            .ok_or("Missing connections")?;
        for i in (0..sets.len()).rev() {
            let Some(path) = sets.get(i).and_then(Value::as_sequence) else {
                continue;
            };
            if path.len() == 1
                && path.get(0).is_some_and(|v| {
                    v.as_str() == Some(name)
                        || v.as_mapping().is_some_and(|m| m.get_str(name).is_some())
                })
            {
                sets.remove_at(i);
                self.changes
                    .ops
                    .push(PatchOp::remove(format!("/connections/{i}")));
            }
        }
        self.changes
            .ops
            .push(PatchOp::remove(format!("/{section}/{}", token(name))));
        Ok(())
    }
}
