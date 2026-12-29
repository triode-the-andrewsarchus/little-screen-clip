//! Object operations preserve the source order of each composition. A group
//! ID is the outermost entry in the native inner-to-outer group list.
use super::*;
mod copy;

#[derive(Clone, Debug)]
pub enum LayerAction {
    Duplicate([f64; 2]),
    Group,
    Ungroup,
    Front,
    Back,
    Beside { target: String, above: bool },
}

impl Scene {
    pub(super) fn layers(
        &self,
        document: &mut Document,
        ids: &[String],
        action: LayerAction,
    ) -> Result<(), Error> {
        let selection = self.selection(ids)?;
        let source = elements(&self.document)?;
        if selection.is_empty() {
            return Ok(());
        }
        for &index in &selection {
            validate_object(&source[index])?;
        }
        match action {
            LayerAction::Duplicate(by) => self.duplicate(document, &selection, by),
            LayerAction::Group => self.group(document, &selection, true),
            LayerAction::Ungroup => self.group(document, &selection, false),
            LayerAction::Front => self.reorder(document, &selection, source.len()),
            LayerAction::Back => self.reorder(document, &selection, 0),
            LayerAction::Beside { target, above } => {
                let adjacent = self.selection(&[target])?;
                if !selection.is_disjoint(&adjacent) {
                    return Ok(());
                }
                let at = if above {
                    adjacent.last().unwrap() + 1
                } else {
                    *adjacent.first().unwrap()
                };
                self.reorder(document, &selection, at)
            }
        }
    }

    fn group(
        &self,
        document: &mut Document,
        selection: &BTreeSet<usize>,
        join: bool,
    ) -> Result<(), Error> {
        let source = elements(&self.document)?;
        let roots = selection
            .iter()
            .map(|i| &source[*i])
            .filter(|v| !v["containerId"].is_string());
        let mut outer = HashSet::new();
        let mut ungrouped = 0;
        for v in roots {
            if let Some(id) = groups(v).last() {
                outer.insert(id);
            } else {
                ungrouped += 1;
            }
        }
        if join && ungrouped + outer.len() < 2 {
            return Err(invalid("Select two shapes or groups to group together."));
        }
        if !join && outer.is_empty() {
            return Err(invalid("Select a group first."));
        }
        let fresh = uuid::Uuid::new_v4().to_string();
        for &i in selection {
            let mut stack: Vec<_> = groups(&source[i]).collect();
            if join {
                stack.push(&fresh);
            } else if stack.last().is_some_and(|id| outer.contains(*id)) {
                stack.pop();
            } else {
                continue;
            }
            edit(document, i, |shape| {
                shape.set_raw("groupIds", json!(stack));
                Ok(())
            })?;
        }
        Ok(())
    }
}

fn validate_object(value: &Value) -> Result<(), Error> {
    if value["frameId"].is_string()
        || matches!(value["type"].as_str(), Some("frame" | "magicframe"))
    {
        return Err(invalid("Edit frame membership and stacking in Source."));
    }
    let ids = &value["groupIds"];
    if !ids.is_null()
        && ids
            .as_array()
            .is_none_or(|list| list.iter().any(|g| g.as_str().is_none_or(str::is_empty)))
    {
        return Err(invalid("Check this object's group identifiers in Source."));
    }
    Ok(())
}

impl Item {
    /// Frame contents and protected records keep their own stack slots.
    pub fn can_stack(&self) -> bool {
        !self.locked
            && !self.in_frame
            && !matches!(
                self.kind,
                Kind::Unknown(_) | Kind::Selection | Kind::Draw | Kind::Frame | Kind::Magicframe
            )
    }
}

impl Scene {
    /// In an indexed file the fractional keys belong to array positions.
    /// Transfer keys with those slots, skipping malformed, locked and deleted
    /// records without changing the relative order of either set of objects.
    fn reorder(
        &self,
        document: &mut Document,
        selected: &BTreeSet<usize>,
        at: usize,
    ) -> Result<(), Error> {
        let old = elements(document)?;
        let slots: Vec<_> = self
            .items
            .iter()
            .filter(|item| item.can_stack())
            .map(|item| item.index)
            .collect();
        let rest = slots.iter().copied().filter(|i| !selected.contains(i));
        let order = rest
            .clone()
            .take_while(|i| *i < at)
            .chain(selected.iter().copied())
            .chain(rest.skip_while(|i| *i < at));
        let mut next = old.to_vec();
        for (i, from) in slots.iter().copied().zip(order) {
            if i == from {
                continue;
            }
            let mut object = old[from].as_object().unwrap().clone();
            let key = old[i].get("index");
            let reindexed = key != object.get("index");
            if let Some(index) = key {
                object.insert("index".into(), index.clone());
            } else {
                object.remove("index");
            }
            let mut item = Element::from_object(object);
            if reindexed || selected.contains(&from) {
                advance_version(&mut item)?;
            }
            next[i] = Value::Object(item.into_object());
        }
        document.set_root("elements", Value::Array(next))
    }
}
