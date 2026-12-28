//! A timeline row is not necessarily a source line. SeqDiag can put many
//! child statements between one call operator and its return on screen.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Position {
    #[default]
    End,
    Before(usize),
    After(usize),
    Inside(usize), // the return row at the end of the call body
}

impl Position {
    pub(super) fn index(self, count: usize) -> usize {
        match self {
            Self::End => count,
            Self::Before(i) | Self::Inside(i) => i,
            Self::After(i) => i + 1,
        }
    }

    fn name(self, lanes: &Lanes) -> String {
        match self {
            Self::End => "At end".into(),
            Self::Before(i) => format!("Before #{}", i + 1),
            Self::After(i) => format!("After #{}", i + 1),
            Self::Inside(i) => format!("Inside #{}", lanes.messages[i].mate.unwrap_or(i) + 1),
        }
    }
}

impl Graph {
    pub(super) fn insertion_choices(&self, i: usize) -> Vec<Position> {
        let e = &self.links[i];
        let Some(partner) = self.lanes.messages[i].mate else {
            return if e.line.is_some() {
                vec![Position::Before(i), Position::After(i)]
            } else {
                vec![]
            };
        };
        // A multi-operator chain shares a single pair of braces.
        if self
            .links
            .iter()
            .filter(|edge| edge.range == e.range)
            .count()
            != 2
        {
            return vec![];
        }
        let (call, reply) = (i.min(partner), i.max(partner));
        vec![
            Position::Before(call),
            Position::Inside(reply),
            Position::After(reply),
        ]
    }

    pub(super) fn message_bar(&mut self, ui: &mut Ui, compact: bool) {
        let pair = self.lanes.paired;
        let width = if compact {
            ui.spacing_mut().item_spacing.x = 4.;
            let space = (ui.available_width() - 141.).clamp(150., 260.);
            if pair { space * 0.5 } else { space }
        } else if pair {
            112.
        } else {
            208.
        };
        field(ui, &mut self.message, "Message", width);
        if self.lanes.paired {
            field(ui, &mut self.lanes.return_text, "Return", width);
        }
        if compact {
            let label = if pair {
                "Call + return"
            } else if self.reply {
                "Reply"
            } else {
                "Request"
            };
            egui::ComboBox::from_id_salt("sequence_kind")
                .width(120.)
                .selected_text(label)
                .show_ui(ui, |ui| self.message_type(ui));
        } else {
            self.message_type(ui);
            self.position_menu(ui, 118.);
        }
    }

    fn message_type(&mut self, ui: &mut Ui) {
        if ui
            .selectable_label(!self.reply && !self.lanes.paired, "Request")
            .clicked()
        {
            self.reply = false;
            self.lanes.paired = false;
        }
        if ui.selectable_label(self.reply, "Reply").clicked() {
            self.reply = true;
            self.lanes.paired = false;
        }
        if self.format == Format::Seqdiag
            && ui
                .selectable_label(self.lanes.paired, "Call + return")
                .on_hover_text("Send a call and add a linked return arrow")
                .clicked()
        {
            self.reply = false;
            self.lanes.paired = true;
            if self.lanes.return_text.is_empty() {
                self.lanes.return_text = "Result".into();
            }
        }
    }

    pub(super) fn position_menu(&mut self, ui: &mut Ui, width: f32) {
        let options = self
            .selected
            .map(|i| self.insertion_choices(i))
            .unwrap_or_default();
        let old = self.lanes.insertion;
        let mut next = old;
        ui.add_enabled_ui(!options.is_empty() || old != Position::End, |ui| {
            egui::ComboBox::from_id_salt("sequence_insert")
                .width(width)
                .selected_text(old.name(&self.lanes))
                .show_ui(ui, |ui| {
                    ui.weak("Place new message");
                    for option in std::iter::once(Position::End).chain(options) {
                        ui.selectable_value(&mut next, option, option.name(&self.lanes));
                    }
                });
        })
        .response
        .on_disabled_hover_text("Select a message to insert before, after or inside it")
        .on_hover_text("Where to place a message sent from the participant headers");
        if next != old {
            self.lanes.insertion = next;
            self.note = None;
        }
    }

    pub(super) fn send(&mut self, s: &str, v: &mut View, from: usize, to: usize) -> Option<String> {
        self.board.cancel();
        let pos = self.lanes.insertion;
        match self.message_at(s, from, to, pos, self.reply) {
            Some(draft) => {
                v.focus = Some(Drag::Message(pos.index(self.links.len())).key());
                Some(draft)
            }
            None => {
                self.note = Some(
                    "Enter labels without syntax markers. Keep the timeline within 256 messages."
                        .into(),
                );
                None
            }
        }
    }

    pub(super) fn message_at(
        &self,
        s: &str,
        from: usize,
        to: usize,
        at: Position,
        reply: bool,
    ) -> Option<String> {
        let text = self.message_statement(from, to, reply)?;
        match at {
            Position::End => {
                if let Some(doc) = &self.lanes.index {
                    let insertion = doc.sections[0].insertion(s, text.trim());
                    Some(patches(s, vec![insertion]))
                } else {
                    Some(insert(s, self.end, &text))
                }
            }
            Position::Before(i) | Position::After(i) => {
                let span = self.message_span(s, i)?;
                let after = matches!(at, Position::After(_));
                Some(insert_beside(s, span, text.trim(), after))
            }
            Position::Inside(i) => self.inside_call(s, i, text.trim()),
        }
    }

    fn message_statement(&self, from: usize, to: usize, reply: bool) -> Option<String> {
        let paired = self.format == Format::Seqdiag && self.lanes.paired && !reply;
        if !valid_text(&self.message) || self.links.len() + 1 + usize::from(paired) > 256 {
            return None;
        }
        let (a, b) = (&self.nodes[from].id, &self.nodes[to].id);
        let label = self.message.trim();
        Some(match self.format {
            Format::Seqdiag if paired => {
                let result = self.lanes.return_text.trim();
                if !valid_text(result) {
                    return None;
                }
                format!("  {a} => {b} [label = \"{label}\", return = \"{result}\"];")
            }
            Format::Seqdiag if reply => format!("  {b} <-- {a} [label = \"{label}\"];"),
            Format::Mermaid if reply => format!("    {a}-->>{b}: {label}"),
            Format::Plantuml if reply => format!("{a} --> {b}: {label}"),
            _ => self.relation(a, b),
        })
    }

    fn message_span(&self, s: &str, i: usize) -> Option<Range<usize>> {
        let link = &self.links[i];
        if let Some(span) = &link.line {
            return Some(span.clone());
        }
        let doc = self.lanes.index.as_ref()?;
        self.lanes.messages[i].mate?;
        let section = doc
            .sections
            .iter()
            .find(|sec| sec.heading.span == link.range);
        let span = section.map_or_else(|| link.range.clone(), blocks::Section::span);
        Some(
            blocks::Entry {
                span,
                ..Default::default()
            }
            .removable(s),
        )
    }

    fn inside_call(&self, s: &str, reply: usize, text: &str) -> Option<String> {
        if self.lanes.messages[reply].kind != Delivery::Return {
            return None;
        }
        let doc = self.lanes.index.as_ref()?;
        let span = &self.links[reply].range;
        if let Some(sec) = doc.sections.iter().find(|sec| &sec.heading.span == span) {
            return Some(patches(s, vec![sec.insertion(s, text)]));
        }
        // Turn a simple call into a scope. Keep the header and options
        // byte-for-byte, replace only its terminator and retain trailing notes.
        let end = span.end;
        let nl = newline(s);
        let before = s[..span.start].rsplit('\n').next()?;
        let indent = &before[..before.len() - before.trim_start().len()];
        let tail = &s[end..];
        let next = tail.trim_start_matches([' ', '\t']);
        let (from, to) = if next.starts_with(';') {
            let semi = s.len() - next.len();
            (semi, semi + 1)
        } else {
            (end, end)
        };
        let body = format!(" {{{nl}{indent}  {text}{nl}{indent}}}");
        Some(replace(s, from..to, &body))
    }
}

fn insert_beside(s: &str, span: Range<usize>, text: &str, after: bool) -> String {
    let at = if after { span.end } else { span.start };
    let original = &s[span];
    let indent = &original[..original.len() - original.trim_start().len()];
    let nl = newline(s);
    let chunk = if at == 0 || s[..at].ends_with('\n') {
        format!("{indent}{text}{nl}")
    } else if at == s.len() {
        format!("{nl}{indent}{text}")
    } else if after {
        format!(" {text}")
    } else {
        format!("{text} ")
    };
    replace(s, at..at, &chunk)
}
