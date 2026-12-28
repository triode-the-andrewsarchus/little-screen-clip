//! Keep an immutable press target and derive the pending source operation
//! from the current pointer. Commit only when the button is released.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::text_editor::builder::ports) enum Drag {
    Pan,
    Item(Target),
    Width { pin: usize, anchor: f32, start: u16 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Drop {
    Direction(usize, Direction),
    Exchange(usize, usize),
    Sections(usize, usize),
    Link(usize, usize),
    Width(usize, u16),
}

impl Sheet {
    pub(super) fn grip(&self, s: &str, ports: &Ports) -> Option<(usize, u16, Pos2)> {
        let Target::Pin(i) = ports.selected? else {
            return None;
        };
        let page = ports.page();
        let d = &page.groups[page.ports[i].group];
        let Width::Bits(bits) = d.width(s, page.vhdl) else {
            return None;
        };
        if !d.editable_width(s, page.vhdl) || bits > 4096 || ports.form != ports.original {
            return None;
        }
        let r = self.rect(Target::Pin(i))?;
        let x = if d.dir.right() {
            r.right() + 12.
        } else {
            r.left() - 12.
        };
        let center = pos2(x, r.center().y);
        self.r
            .shrink(6.)
            .contains(center)
            .then_some((i, bits, center))
    }

    pub(super) fn intent(&self, page: &Page, drag: Drag, pt: Pos2) -> Option<Drop> {
        match drag {
            Drag::Pan => None,
            Drag::Item(Target::Pin(i)) => self.pin_intent(page, i, pt),
            Drag::Item(Target::Parameter(i)) => match self.hit(pt)? {
                Target::Pin(j) => Some(Drop::Link(j, i)),
                _ => None,
            },
            Drag::Item(Target::Section(i)) => {
                let section = match self.hit(pt)? {
                    Target::Section(j) => j,
                    Target::Pin(j) => page.groups[page.ports[j].group].section,
                    _ => return None,
                };
                (section != i).then_some(Drop::Sections(i, section))
            }
            Drag::Width { pin, anchor, start } => {
                let right = page.groups[page.ports[pin].group].dir.right();
                let dx = if right { pt.x - anchor } else { anchor - pt.x };
                let width = (f32::from(start) + (dx / 8.).round()).clamp(1., 4096.) as u16;
                (width != start).then_some(Drop::Width(pin, width))
            }
            _ => None,
        }
    }

    fn pin_intent(&self, page: &Page, i: usize, pt: Pos2) -> Option<Drop> {
        let decl = &page.groups[page.ports[i].group];
        match self.hit(pt) {
            Some(Target::Parameter(j)) => return Some(Drop::Link(i, j)),
            Some(Target::Pin(j)) => {
                if i == j {
                    return None;
                }
                let other = page.groups[page.ports[j].group].dir;
                return Some(if other.right() == decl.dir.right() {
                    Drop::Exchange(i, j)
                } else {
                    Drop::Direction(i, other)
                });
            }
            _ => {}
        }
        let center = self.rect(Target::Section(decl.section))?.center().x;
        let right = pt.x > center;
        if right == decl.dir.right() || (pt.x - center).abs() < 8. {
            return None;
        }
        Some(Drop::Direction(
            i,
            if right {
                Direction::Output
            } else {
                Direction::Input
            },
        ))
    }
}

impl Drop {
    pub(super) fn blocked(self, s: &str, page: &Page) -> Option<&'static str> {
        let d = |i: usize| &page.groups[page.ports[i].group];
        match self {
            Self::Direction(i, dir) if !d(i).accepts(s, dir) => {
                Some("Change the register type in Source first.")
            }
            Self::Exchange(i, j) if d(i).comments || d(j).comments => {
                Some("Move these comments with the pins in Source.")
            }
            Self::Sections(i, j) if page.block(s, i).is_none() || page.block(s, j).is_none() => {
                Some("Only named sections with clear boundaries can move.")
            }
            Self::Link(i, _) if !d(i).editable_width(s, page.vhdl) => {
                Some("This pin has a custom range or default. Use Source.")
            }
            Self::Link(_, j) if !page.params[j].allows_width(s) => {
                Some("Choose a positive numeric width.")
            }
            Self::Link(i, j)
                if d(i).width(s, page.vhdl) == Width::Parameter(page.params[j].name.clone()) =>
            {
                Some("Already linked to this width.")
            }
            _ => None,
        }
    }

    pub(super) fn apply(self, page: &Page, s: &str) -> Option<(String, String)> {
        let pin = match self {
            Self::Sections(i, j) => {
                return Some((page.exchange_sections(s, i, j)?, format!("#{j}")));
            }
            Self::Exchange(i, j) => {
                return Some((page.exchange(s, i, j)?, page.ports[i].name.clone()));
            }
            Self::Width(i, _) | Self::Direction(i, _) | Self::Link(i, _) => i,
        };
        let mut form = Form::read(s, page, Target::Pin(pin));
        match self {
            Self::Width(_, n) => form.width = Width::Bits(n),
            Self::Direction(_, dir) => form.dir = dir,
            Self::Link(_, i) => form.width = Width::Parameter(page.params[i].name.clone()),
            _ => unreachable!(),
        }
        Some((page.edit(s, pin, &form)?, form.name))
    }
}
