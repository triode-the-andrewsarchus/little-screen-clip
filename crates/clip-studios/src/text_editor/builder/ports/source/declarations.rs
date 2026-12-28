use super::*;

impl Document<'_> {
    pub(super) fn declarations(&self, page: &mut Page) -> Result<(), String> {
        let body = page.body.clone();
        let mut headings = self
            .sections
            .iter()
            .filter(|m| body.contains(&m.start))
            .peekable();
        let separator = if self.vhdl { ';' } else { ',' };
        let re =
            Regex::new(r"(?s)^(input|output|inout)\s+(.*?)\b([A-Za-z_][A-Za-z_0-9]*)$").unwrap();
        for (span, sep) in self.items(page.body.clone(), separator) {
            let heading = headings.next_if(|m| m.end <= span.start);
            if headings.peek().is_some_and(|m| m.start < span.end) {
                return Err("Place each section heading before its first declaration.".into());
            }
            self.port_entry(page, &re, span, sep, heading)?;
        }
        if headings.next().is_some() {
            return Err("Add a port after the last section heading.".into());
        }
        self.bind_ports(page)
    }

    fn port_entry(
        &self,
        page: &mut Page,
        re: &Regex,
        span: Span,
        separator: Option<usize>,
        heading: Option<&Span>,
    ) -> Result<(), String> {
        if heading.is_none() && !self.vhdl && identifier(&self.clean[span.clone()], false) {
            return Self::extend_group(&mut page.groups, span, separator);
        }
        if heading.is_some() || page.sections.is_empty() {
            page.sections
                .push(self.section(heading, page.groups.len())?);
        }
        let mut declaration = if self.vhdl {
            self.vhdl_port(span)
        } else {
            self.verilog_port(span, re)
        }
        .ok_or("Use Source for this port declaration.")?;
        declaration.separator = separator;
        declaration.section = page.sections.len() - 1;
        page.groups.push(declaration);
        Ok(())
    }

    // A bare Verilog identifier inherits the preceding direction and type.
    fn extend_group(
        groups: &mut [Declaration],
        span: Span,
        separator: Option<usize>,
    ) -> Result<(), String> {
        let last = groups
            .last_mut()
            .ok_or("Use inline declarations for Verilog ports.")?;
        last.span.end = span.end;
        last.names.push(span);
        last.separator = separator;
        Ok(())
    }

    fn bind_ports(&self, page: &mut Page) -> Result<(), String> {
        let mut seen: BTreeSet<_> = page
            .params
            .iter()
            .map(|p| key(&p.name, page.vhdl))
            .collect();
        for (index, decl) in page.groups.iter_mut().enumerate() {
            decl.comments = self.source[decl.span.clone()] != self.clean[decl.span.clone()];
            for span in &decl.names {
                let name = &self.source[span.clone()];
                let k = key(name, page.vhdl);
                if !identifier(name, page.vhdl) || !seen.insert(k) {
                    return Err("Use unique, simple port names.".into());
                }
                if page.ports.len() + page.params.len() >= 512 {
                    return Err("This symbol exceeds 512 pins and parameters.".into());
                }
                page.ports.push(Port {
                    name: name.into(),
                    span: span.clone(),
                    group: index,
                    id: marker(&page.prefix, "port", decl.dir, name),
                    referenced: false,
                });
            }
        }
        Ok(())
    }

    fn vhdl_port(&self, span: Span) -> Option<Declaration> {
        let raw = &self.clean[span.clone()];
        let split = span.start + raw.find(':')?;
        let names = self
            .items(span.start..split, ',')
            .into_iter()
            .map(|x| x.0)
            .collect::<Vec<_>>();
        let at = trimmed(&self.clean, split + 1..span.end).start;
        let mode = at..at + self.clean[at..span.end].find(char::is_whitespace)?;
        let end = self.clean[mode.end..span.end]
            .find(":=")
            .map_or(span.end, |i| i + mode.end);
        let ty = trimmed(&self.clean, mode.end..end);
        self.declaration(span, names, mode, ty)
    }
    fn verilog_port(&self, span: Span, re: &Regex) -> Option<Declaration> {
        let raw = &self.clean[span.clone()];
        let c = re.captures(raw)?;
        let range = |i| {
            c.get(i)
                .map(|m| m.start() + span.start..m.end() + span.start)
        };
        let mode = range(1)?;
        let name = range(3)?;
        let ty = trimmed(&self.clean, mode.end..name.start);
        self.declaration(span, vec![name], mode, ty)
    }
    fn declaration(
        &self,
        span: Span,
        names: Vec<Span>,
        mode: Span,
        ty: Span,
    ) -> Option<Declaration> {
        let token = &self.clean[mode.clone()];
        let dir = Direction::ALL
            .into_iter()
            .find(|d| token.eq_ignore_ascii_case(d.code(self.vhdl)))?;
        (!names.is_empty()).then_some(Declaration {
            span,
            mode,
            names,
            ty,
            dir,
            section: 0,
            separator: None,
            comments: false,
        })
    }
    fn section(&self, meta: Option<&Span>, first: usize) -> Result<Section, String> {
        let Some(span) = meta else {
            return Ok(Section {
                first,
                ..Default::default()
            });
        };
        let raw = &self.source[span.clone()];
        let range = raw
            .find("{{")
            .zip(raw.rfind("}}"))
            .filter(|(a, b)| a + 2 <= *b);
        let (left, right) = range.ok_or("Use double braces around the Symbolator section name.")?;
        let body = span.start + left + 2..span.start + right;
        let split = self.source[body.clone()].find('|').map(|n| body.start + n);
        let class = trimmed(self.source, body.start..split.unwrap_or(body.end));
        let title = trimmed(self.source, split.map_or(body.end, |at| at + 1)..body.end);
        Ok(Section {
            heading: Some(trimmed(self.source, span.clone())),
            class,
            title,
            first,
        })
    }
}

fn identifier(name: &str, vhdl: bool) -> bool {
    let bare = if vhdl {
        name
    } else {
        name.trim_start_matches('_')
    };
    simple_identifier(bare)
}

impl Page {
    pub fn valid_name(&self, name: &str, selected: Option<usize>) -> bool {
        if name.len() > 96
            || !identifier(name, self.vhdl)
            || self.vhdl && (name.contains("__") || name.ends_with('_'))
        {
            return false;
        }
        let k = key(name, self.vhdl);
        let keywords = "wire tri signed unsigned reg logic in out input inout output module endmodule component package entity is library use begin end architecture signal port generic parameter always case for if or and not true false process integer std_logic std_logic_vector assign";
        !keywords.split_whitespace().any(|word| word == k)
            && !self.used.contains(&k)
            && !self.params.iter().any(|p| key(&p.name, self.vhdl) == k)
            && !self
                .ports
                .iter()
                .enumerate()
                .any(|(i, port)| selected != Some(i) && key(&port.name, self.vhdl) == k)
    }
}

impl Declaration {
    pub fn accepts(&self, s: &str, dir: Direction) -> bool {
        dir == Direction::Output
            || !s[self.ty.clone()]
                .split([' ', '[', '\n', '\t'])
                .any(|word| word == "reg")
    }
}
