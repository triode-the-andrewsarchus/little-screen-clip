//! Qualify nested DSL identifiers before the model and view passes resolve them.

use std::collections::HashSet;

use crate::ast::{ElementKind, ElementNode, GroupNode, ModelNode, RelationshipNode};
use crate::error::{ParseError, Result};

pub(crate) fn qualify_model(model: &mut ModelNode) -> Result<()> {
    let mut names = HashSet::new();
    visit_model(model, &mut |_, _, qualified| {
        if let Some(name) = qualified {
            if !names.insert(name.to_owned()) {
                return Err(ParseError {
                    message: format!("Duplicate model identifier '{name}'"),
                    location: None,
                }
                .into());
            }
        }
        Ok(())
    })?;
    visit_model(model, &mut |element, parent, qualified| {
        let scope = qualified
            .filter(|name| !name.contains('\0'))
            .unwrap_or(parent);
        for relationship in &mut element.relationships {
            bind_relationship(relationship, scope, &names);
        }
        if matches!(
            element.kind,
            ElementKind::ContainerInstance
                | ElementKind::SoftwareSystemInstance
                | ElementKind::InstanceOf
        ) {
            bind_name(&mut element.name, parent, &names);
        }
        element.identifier = qualified.map(str::to_owned);
        Ok(())
    })?;
    for environment in &mut model.deployment_environments {
        let scope = environment.identifier.as_deref().unwrap_or("");
        for relationship in &mut environment.relationships {
            bind_relationship(relationship, scope, &names);
        }
    }
    Ok(())
}

type Visitor<'a> = dyn FnMut(&mut ElementNode, &str, Option<&str>) -> Result<()> + 'a;

fn visit_model(model: &mut ModelNode, visit: &mut Visitor<'_>) -> Result<()> {
    visit_elements(&mut model.elements, "", visit)?;
    visit_groups(&mut model.groups, visit)?;
    if let Some(enterprise) = &mut model.enterprise {
        visit_elements(&mut enterprise.elements, "", visit)?;
        visit_groups(&mut enterprise.groups, visit)?;
    }
    for environment in &mut model.deployment_environments {
        visit_elements(
            &mut environment.children,
            environment.identifier.as_deref().unwrap_or(""),
            visit,
        )?;
    }
    Ok(())
}

fn visit_groups(groups: &mut [GroupNode], visit: &mut Visitor<'_>) -> Result<()> {
    for group in groups {
        visit_elements(&mut group.elements, "", visit)?;
        visit_groups(&mut group.groups, visit)?;
    }
    Ok(())
}

fn visit_elements(
    elements: &mut [ElementNode],
    parent: &str,
    visit: &mut Visitor<'_>,
) -> Result<()> {
    for element in elements {
        let qualified = element.identifier.as_ref().map(|alias| {
            if parent.is_empty() {
                alias.clone()
            } else {
                format!("{parent}.{alias}")
            }
        });
        visit(element, parent, qualified.as_deref())?;
        let scope = qualified
            .as_deref()
            .filter(|name| !name.contains('\0'))
            .unwrap_or(parent);
        visit_elements(&mut element.children, scope, visit)?;
    }
    Ok(())
}

fn bind_relationship(relationship: &mut RelationshipNode, scope: &str, names: &HashSet<String>) {
    bind_name(&mut relationship.source, scope, names);
    bind_name(&mut relationship.destination, scope, names);
}

fn bind_name(name: &mut String, mut scope: &str, names: &HashSet<String>) {
    while !scope.is_empty() {
        let local = format!("{scope}.{name}");
        if names.contains(&local) {
            *name = local;
            return;
        }
        scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
    }
}
