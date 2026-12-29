//! Follow printed rows rather than source order. Opposite sides may
//! have different numbers of pins and interleaved HDL declarations.
use super::*;
use egui::Key;

impl Sheet {
    fn neighbor(&self, page: &Page, selected: Option<Target>, key: Key) -> Option<Target> {
        let Some(current) = selected.filter(|t| self.rect(*t).is_some()) else {
            return self.targets.first().map(|(target, _)| *target);
        };
        let origin = self.rect(current)?.center().y;
        let side = |target| match target {
            Target::Pin(i) => Some(page.groups[page.ports[i].group].dir.right()),
            Target::Parameter(_) => Some(false),
            _ => None,
        };
        let wanted = match key {
            Key::ArrowRight => Some(true),
            Key::ArrowLeft => Some(false),
            _ => side(current),
        };
        self.targets
            .iter()
            .filter_map(|&(target, rect)| {
                let right = side(target)?;
                if wanted.is_some_and(|v| v != right) {
                    return None;
                }
                let delta = rect.center().y - origin;
                let eligible = match key {
                    Key::ArrowUp => delta < -1.,
                    Key::ArrowDown => delta > 1.,
                    _ => side(current) != wanted,
                };
                eligible.then_some((target, delta.abs()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|pair| pair.0)
    }
}

impl Ports {
    pub(super) fn navigate(
        &mut self,
        ui: &Ui,
        r: &egui::Response,
        s: &str,
        sheet: &Sheet,
    ) -> Option<(String, String)> {
        let key = drawing::focus_key(
            ui,
            r,
            &[
                Key::Insert,
                Key::Delete,
                Key::Enter,
                Key::F2,
                Key::Plus,
                Key::Equals,
                Key::Minus,
            ],
        )?;
        match key {
            Key::Insert => self.create(s, Target::New),
            Key::Enter | Key::F2 => self.focus = true,
            Key::Delete => {
                let page = self.page();
                let text = match self.selected? {
                    Target::Pin(i) => page.remove(s, i),
                    Target::Parameter(i) => page.remove_parameter(s, i),
                    Target::Section(i) => page.sections[i].merge(s),
                    _ => None,
                };
                if let Some(next) = text {
                    return Some((next, String::new()));
                }
                self.note = Some("Keep referenced names and each section’s last pin.");
            }
            Key::Plus | Key::Equals | Key::Minus => return self.step(s, key != Key::Minus),
            _ => {
                if let Some(to) = sheet.neighbor(self.page(), self.selected, key) {
                    self.jump(s, to);
                }
            }
        }
        None
    }

    fn step(&mut self, s: &str, add: bool) -> Option<(String, String)> {
        let page = self.page();
        match self.selected? {
            Target::Pin(i) => {
                let d = &page.groups[page.ports[i].group];
                if let Width::Bits(start) = d.width(s, page.vhdl)
                    && start <= 4096
                    && d.editable_width(s, page.vhdl)
                {
                    let n = if add {
                        (start + 1).min(4096)
                    } else {
                        (start - 1).max(1)
                    };
                    return Drop::Width(i, n).apply(page, s);
                }
                self.note = Some("Select the driving width to edit its default.");
            }
            Target::Parameter(i) => {
                let n = page.params[i].number(s)?;
                let next = if add {
                    n.checked_add(1)?
                } else {
                    n.checked_sub(1)?
                };
                let mut form = Form::read(s, page, Target::Parameter(i));
                form.value = next.to_string();
                match page.parameter_changes(s, i, &form) {
                    Ok(changes) => return Some((patches(s, changes), form.name)),
                    Err(msg) => self.note = Some(msg),
                }
            }
            _ => {}
        }
        None
    }
}
