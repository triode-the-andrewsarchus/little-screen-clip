//! Network boundaries, addresses and host statements come from the shared
//! BlockDiag source scanner. Repeated host names join a single machine.
use super::*;

pub(in super::super) fn network(s: &str) -> Result<Document, String> {
    let model = blocks::Document::read(s)?;
    let mut doc = Document {
        end: model
            .sections
            .first()
            .ok_or("Missing nwdiag block.")?
            .body
            .end,
        ..Default::default()
    };
    let mut last = HashMap::new();
    for (index, section) in model.sections.iter().enumerate().skip(1) {
        if section.heading.term(s, 0) != Some("network") {
            continue;
        }
        let token = section
            .heading
            .terms
            .get(1)
            .map(|span| blocks::content(s, span.clone()));
        let name = token
            .as_ref()
            .map(|r| s[r.clone()].to_owned())
            .unwrap_or_else(|| format!("Network {index}"));
        let mut group = Group::new(&name, section.heading.span.clone());
        if s[section.body.end..].starts_with('}') {
            group.declaration = owned_line(s, &(group.header.start..section.body.end + 1));
        }
        group.references.extend(token);
        group.insertion = Insertion::Section(index);
        group.address = model
            .property(s, index, "address")
            .map(|r| blocks::content(s, r));
        if let Some(address) = group.address.clone() {
            group.description = s[address].to_owned();
        }
        for host in model
            .entries
            .iter()
            .filter(|entry| entry.owner == index && entry.assignment(s).is_none())
        {
            let [key] = host.terms.as_slice() else {
                doc.warning =
                    Some("Use Source for connections or combined host declarations.".into());
                continue;
            };
            let id = blocks::content(s, key.clone());
            let name = &s[id.clone()];
            let port = row(doc.groups.len(), group.fields.len());
            if let Some(old) = last.insert(name, port) {
                doc.links.push(shared(old, port, host.span.clone()));
            }
            let addr = host
                .option(s, "address")
                .map(|token| blocks::content(s, token));
            group.fields.push(Member {
                name: name.into(),
                identifier: Some(id),
                kind: addr
                    .as_ref()
                    .map_or_else(String::new, |r| s[r.clone()].to_owned()),
                source: host.span.clone(),
                typed: addr,
                remove: Some(host.removable(s)),
                options: Options::Host(host.append),
                ..Default::default()
            });
        }
        doc.groups.push(group);
        doc.check_limits()?;
    }
    doc.network = Some(model);
    Ok(doc)
}

fn shared(from: Port, to: Port, source: Range<usize>) -> Link {
    Link {
        from,
        to,
        source,
        style: "host".into(),
        token: None,
        label: String::new(),
        caption: None,
        remove: None,
        targets: Default::default(),
        numbers: Default::default(),
        values: Default::default(),
    }
}
