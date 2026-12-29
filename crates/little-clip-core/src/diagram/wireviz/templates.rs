//! Expand component references in a disposable preview value. Keep the YAML
//! document and every edit path in authored coordinates.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
struct Instances {
    copies: Vec<(String, String)>,
    counts: HashMap<String, usize>,
    direct: HashSet<String>,
    bytes: usize,
}

pub(super) fn expand(value: &mut Value) -> Result<bool, String> {
    let Some(root) = value.as_mapping_mut() else {
        return Ok(false);
    };
    let separator = root
        .get_str("options")
        .and_then(Value::as_mapping)
        .and_then(|m| m.get_str("template_separator"))
        .and_then(Value::as_str)
        .unwrap_or(".")
        .to_owned();
    if separator.is_empty() {
        return Ok(false);
    }
    let Some(sets) = root
        .get_mut(&Value::from("connections"))
        .and_then(Value::as_sequence_mut)
        .filter(|sets| sets.len() <= 1024)
    else {
        return Ok(false);
    };
    let mut plan = Instances::default();
    for items in sets.iter_mut() {
        let steps = items
            .as_sequence_mut()
            .filter(|s| s.len() <= 256)
            .ok_or("Invalid connection set")?;
        let width = lane_count(steps.as_slice())?;
        for step in steps.iter_mut() {
            plan.step(step, &separator, width)?;
        }
    }
    if plan.copies.is_empty() {
        return Ok(false);
    }
    plan.install(root)?;
    Ok(true)
}

// WireViz repeats a bare designator once per parallel lane. A mapping
// selects several pins of one component, not a separate copy per pin.
fn lane_count(items: &[Value]) -> Result<usize, String> {
    let mut width = None;
    for item in items {
        let lanes = if let Some(list) = item.as_sequence() {
            list.len()
        } else if let Some(map) = item.as_mapping() {
            if map.len() != 1 {
                return Err("A connection step needs exactly one component".into());
            }
            let (_, selector) = map.iter().next().ok_or("Missing connection component")?;
            connections::selections(selector)?.len()
        } else {
            continue;
        };
        if !(1..=MAX_PINS).contains(&lanes) || width.is_some_and(|n| n != lanes) {
            return Err("Invalid or mismatched parallel lane counts".into());
        }
        width = Some(lanes);
    }
    Ok(width.unwrap_or(1))
}

impl Instances {
    fn step(&mut self, step: &mut Value, separator: &str, width: usize) -> Result<(), String> {
        if let Some(entries) = step.as_mapping_mut() {
            let name = entries
                .iter()
                .next()
                .ok_or("Missing connection component")?
                .0
                .clone();
            if let Some(key) = self.resolve(&name, separator)? {
                let selector = entries.remove(&name).ok_or("Missing template selector")?;
                entries.insert(key, selector);
            }
        } else if let Some(items) = step.as_sequence_mut() {
            for item in items.iter_mut() {
                if let Some(key) = self.resolve(item, separator)? {
                    *item = key;
                }
            }
        } else {
            self.bare_component(step, separator, width)?;
        }
        Ok(())
    }

    // A bare reference may be an arrow, an instance per wire, or one
    // whole connector participating in a component-level mate.
    fn bare_component(
        &mut self,
        step: &mut Value,
        separator: &str,
        width: usize,
    ) -> Result<(), String> {
        let text = step.as_str().ok_or("Expected a component designator")?;
        if connections::arrow(text, false).is_some() {
            // A short scalar fans out across every lane before the model
            // validates the complete path. Account for those copies too.
            self.charge(edits::value_size(step).saturating_mul(width))?;
            *step = Value::from(vec![step.clone(); width]);
        } else if width > 1 && text.contains(separator) {
            let names = (0..width)
                .map(|_| {
                    self.resolve(step, separator)?
                        .ok_or("Missing template name".into())
                })
                .collect::<Result<Vec<_>, String>>()?;
            *step = Value::from(names);
        } else if let Some(key) = self.resolve(step, separator)? {
            *step = key;
        }
        Ok(())
    }

    fn resolve(&mut self, value: &Value, separator: &str) -> Result<Option<Value>, String> {
        let Some(text) = value.as_str() else {
            return Ok(None);
        };
        let Some((template, suffix)) = text.split_once(separator) else {
            self.direct.insert(text.into());
            return Ok(None);
        };
        if template.is_empty() || suffix.contains(separator) {
            return Err(format!("Invalid template reference {text:?}"));
        }
        let name = if suffix.is_empty() {
            let number = self.counts.entry(template.into()).or_default();
            *number += 1;
            format!("__{template}_{number}")
        } else {
            suffix.to_owned()
        };
        self.charge(name.len() + template.len() + 32)?;
        if let Some((_, previous)) = self.copies.iter().find(|(n, _)| n == &name) {
            if previous != template || suffix.is_empty() {
                return Err(format!("Conflicting templates for {name}"));
            }
        } else {
            if self.copies.len() >= MAX_COMPONENTS || self.direct.contains(&name) {
                return Err("Too many instances or a reference precedes its definition".into());
            }
            self.copies.push((name.clone(), template.into()));
        }
        Ok(Some(Value::from(name)))
    }

    fn charge(&mut self, size: usize) -> Result<(), String> {
        self.bytes = self.bytes.saturating_add(size);
        if self.bytes > 1024 * 1024 {
            return Err("WireViz template expansion exceeds the byte budget".into());
        }
        Ok(())
    }

    fn install(mut self, root: &mut Mapping) -> Result<(), String> {
        let copies = std::mem::take(&mut self.copies);
        let sections = definitions(root)?;
        for (name, template) in &copies {
            if sections.contains_key(name) {
                return Err(format!("Instance {name} shadows a component definition"));
            }
            let section = sections
                .get(template)
                .ok_or_else(|| format!("Unknown template {template}"))?;
            let map = root
                .get_mut(&Value::from(*section))
                .and_then(Value::as_mapping_mut)
                .ok_or("Missing template group")?;
            let attrs = map.get_str(template).ok_or("Missing template definition")?;
            self.charge(edits::value_size(attrs))?;
            map.insert(Value::from(name.as_str()), attrs.clone());
        }
        // Template definitions alone are not spare, unused components.
        for (_, template) in copies {
            if !self.direct.contains(&template) {
                let key = Value::from(sections[&template]);
                if let Some(map) = root.get_mut(&key).and_then(Value::as_mapping_mut) {
                    map.remove(&Value::from(template));
                }
            }
        }
        Ok(())
    }
}

// Index authored definitions only. Instances cannot shadow a component
// or become a second layer of templates via the expansion order.
fn definitions(root: &Mapping) -> Result<HashMap<String, &'static str>, String> {
    let mut sections = HashMap::new();
    for group in ["connectors", "cables"] {
        for (name, _) in attributes::components(root, group)? {
            if sections.insert(name.to_owned(), group).is_some() {
                return Err(format!("Duplicate designator {name}"));
            }
        }
    }
    if sections.len() > MAX_COMPONENTS {
        return Err("WireViz exceeds the component budget".into());
    }
    Ok(sections)
}
