//! Read declarations in source order. Peer links insert anonymous networks
//! between the named trunks, including an implicit first row when necessary.
use super::*;

impl<'a> Diagram<'a> {
    pub(super) fn read(s: &'a str, doc: &Document) -> Option<Self> {
        let mut diagram = Self {
            hosts: Vec::new(),
            nets: Vec::new(),
            groups: Vec::new(),
            size: 11,
            fill: "#b9cbe4",
            external: true,
        };
        for e in doc.entries.iter().filter(|e| e.owner == 0) {
            if let Some((key, v)) = assignment(s, e) {
                match key {
                    "default_fontsize" => diagram.size = number(v, 6, 28)?,
                    "default_network_color" => diagram.fill = color(v)?,
                    "external_connector" if v == "none" => diagram.external = false,
                    _ => return None,
                }
            }
        }
        diagram.section(s, doc, 0, None, None)?;
        if diagram.nets.is_empty() || diagram.nets.iter().any(|n| n.members.is_empty()) {
            return None;
        }
        diagram.expose_peers();
        Some(diagram)
    }

    fn section(
        &mut self,
        s: &'a str,
        doc: &Document,
        owner: usize,
        net: Option<usize>,
        group: Option<usize>,
    ) -> Option<()> {
        for statement in statements(doc, owner) {
            match statement {
                Statement::Block(i) if group.is_none() => self.block(s, doc, i, net)?,
                Statement::Block(_) => return None,
                Statement::Item(e) => self.entry(s, e, net, group)?,
            }
        }
        Some(())
    }

    fn block(&mut self, s: &'a str, doc: &Document, i: usize, net: Option<usize>) -> Option<()> {
        let head = &doc.sections[i].heading;
        if head.append.is_some() || head.terms.len() > 2 {
            return None;
        }
        let label = if head.terms.len() == 2 {
            name(s, head, 1)?
        } else {
            ""
        };
        match head.term(s, 0)? {
            "network" if net.is_none() => {
                if !label.is_empty() && self.nets.iter().any(|n| n.label == label) {
                    return None;
                }
                let n = self.network(false)?;
                self.nets[n].label = label;
                self.section(s, doc, i, Some(n), None)
            }
            "group" => {
                let g = self.groups.len();
                self.groups.push(Group {
                    fill: "#f39800",
                    area: None,
                });
                self.section(s, doc, i, net, Some(g))
            }
            _ => None,
        }
    }

    fn entry(
        &mut self,
        s: &'a str,
        e: &Entry,
        net: Option<usize>,
        group: Option<usize>,
    ) -> Option<()> {
        if let Some((key, v)) = assignment(s, e) {
            return self.attribute(net, group, key, v);
        }
        if e.terms.len() != 1 {
            return if net.is_none() && group.is_none() {
                self.peer(s, e)
            } else {
                None
            };
        }
        let index = self.host(name(s, e, 0)?)?;
        let address = self.hosts[index].declare(s, e, group)?;
        if let Some(n) = net {
            self.connect(n, index, address)?;
        } else if !address.is_empty() {
            return None;
        }
        Some(())
    }

    fn attribute(
        &mut self,
        net: Option<usize>,
        group: Option<usize>,
        key: &str,
        v: &'a str,
    ) -> Option<()> {
        match (net, group, key) {
            (_, Some(g), "color") => self.groups[g].fill = color(v)?,
            (Some(n), None, "color") => self.nets[n].fill = color(v)?,
            (Some(n), None, "address") => self.nets[n].address = v,
            (Some(n), None, "label") => self.nets[n].label = v,
            (None, None, _) => {} // Global defaults were read before creating networks.
            _ => return None,
        }
        Some(())
    }

    fn network(&mut self, hidden: bool) -> Option<usize> {
        let n = self.nets.len();
        if n == 32 {
            return None;
        }
        self.nets.push(Network {
            label: "",
            address: "",
            fill: self.fill,
            hidden,
            members: Vec::new(),
            left: i32::MAX,
            right: 0,
            y: FIRST_TRUNK + n as i32 * ROW,
        });
        Some(n)
    }

    fn host(&mut self, id: &'a str) -> Option<usize> {
        if let Some(i) = self.hosts.iter().position(|h| h.node.id == id) {
            return Some(i);
        }
        let i = self.hosts.len();
        if i >= 128 {
            return None;
        }
        self.hosts.push(Host {
            node: Node::new(id),
            addresses: Vec::new(),
            group: None,
            column: None,
        });
        Some(i)
    }

    fn connect(&mut self, network: usize, index: usize, address: &'a str) -> Option<()> {
        let host = &mut self.hosts[index];
        if host.addresses.last().is_some_and(|a| a.0 == network) {
            return address.is_empty().then_some(());
        }
        self.nets[network].members.push(index);
        host.addresses.push((network, address));
        Some(())
    }

    fn peer(&mut self, s: &'a str, e: &Entry) -> Option<()> {
        if e.append.is_some() || e.terms.len().is_multiple_of(2) {
            return None;
        }
        let mut a = self.host(name(s, e, 0)?)?;
        if self.hosts[a].addresses.is_empty() {
            let i = self.network(true)?;
            self.connect(i, a, "")?;
        }
        for t in (1..e.terms.len()).step_by(2) {
            if e.term(s, t)? != "--" {
                return None;
            }
            let b = self.host(name(s, e, t + 1)?)?;
            self.link(a, b)?;
            a = b;
        }
        Some(())
    }

    fn link(&mut self, a: usize, b: usize) -> Option<()> {
        if a == b {
            return None;
        }
        if !self
            .nets
            .iter()
            .any(|n| n.hidden && n.members.contains(&a) && n.members.contains(&b))
        {
            let i = self.network(true)?;
            self.connect(i, a, "")?;
            self.connect(i, b, "")?;
        }
        Some(())
    }

    fn expose_peers(&mut self) {
        let mut outgoing = vec![0; self.hosts.len()];
        for i in 0..self.nets.len() {
            let net = &self.nets[i];
            if !net.hidden || net.members.len() != 2 {
                continue;
            }
            if self
                .nets
                .iter()
                .enumerate()
                .any(|(j, n)| j != i && net.members.iter().all(|h| n.members.contains(h)))
            {
                self.nets[i].hidden = false;
            } else {
                outgoing[net.members[0]] += 1;
            }
        }
        for n in &mut self.nets {
            if n.members.len() == 2 && n.members.iter().any(|&h| outgoing[h] > 1) {
                n.hidden = false;
            }
        }
    }
}

impl<'a> Host<'a> {
    fn declare(&mut self, s: &'a str, entry: &Entry, group: Option<usize>) -> Option<&'a str> {
        if let Some(g) = group
            && self.group.replace(g).is_some_and(|old| old != g)
        {
            return None;
        }
        let mut address = "";
        for (key, v) in options(s, entry)? {
            match (key, v?) {
                ("address", a) => address = a,
                (key, value) => self.node.set(key, value)?,
            }
        }
        Some(address)
    }
}
