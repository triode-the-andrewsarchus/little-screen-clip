use super::*;

pub(super) fn validate_class(options: &[(&str, Option<&str>)]) -> Option<()> {
    for &(key, v) in options {
        match key {
            "color" => color(v?)?,
            "style" => dash(v?)?,
            _ => return None,
        };
    }
    Some(())
}

fn kind(s: &str, flowchart: bool) -> Option<Kind> {
    if let Some(shape) = s.strip_prefix("flowchart.") {
        return symbol(shape);
    }
    Some(match s {
        "box" => Kind::Box,
        "square" => Kind::Square,
        "circle" => Kind::Circle,
        "roundedbox" => Kind::Rounded,
        "ellipse" => Kind::Ellipse,
        "diamond" => Kind::Diamond,
        "beginpoint" => Kind::Begin,
        "endpoint" => Kind::End,
        "note" => Kind::Note,
        "mail" => Kind::Mail,
        "textbox" => Kind::Text,
        "cloud" => Kind::Cloud,
        "minidiamond" => Kind::Mini,
        "actor" => Kind::Actor,
        "dots" => Kind::Dots,
        "none" => Kind::Hidden,
        _ if flowchart => return symbol(s),
        _ => return None,
    })
}

fn symbol(s: &str) -> Option<Kind> {
    Some(match s {
        "condition" => Kind::Diamond,
        "database" => Kind::Database,
        "input" => Kind::Input,
        "loopin" => Kind::LoopIn,
        "loopout" => Kind::LoopOut,
        "terminator" => Kind::Terminator,
        _ => return None,
    })
}

fn dash(s: &str) -> Option<&str> {
    match s {
        "solid" => Some("none"),
        "dashed" => Some("4"),
        "dotted" => Some("2"),
        _ if s.len() <= 32
            && s.contains(',')
            && s.split(',').all(|v| number(v, 1, 64).is_some()) =>
        {
            Some(s)
        }
        _ => None,
    }
}

pub(super) fn portrait(s: &str) -> Option<bool> {
    match s {
        "portrait" => Some(true),
        "landscape" => Some(false),
        _ => None,
    }
}

impl<'a> Settings<'a> {
    pub(super) fn set(&mut self, key: &str, v: &'a str) -> Option<()> {
        match key {
            "node_width" => self.width = number(v, 40, 512)?,
            "node_height" => self.height = number(v, 24, 256)?,
            "span_width" => self.gap_x = number(v, 32, 384)?,
            "span_height" => self.gap_y = number(v, 32, 384)?,
            "default_fontsize" => self.font = number(v, 6, 28)?,
            "shape_namespace" if v == "flowchart" => self.namespace = true,
            "edge_layout" if v == "flowchart" => self.flowchart = true,
            "shadow_style" => {
                self.shadow = match v {
                    "none" => Shadow::None,
                    "solid" => Shadow::Solid,
                    _ => return None,
                }
            }
            _ => self.defaults(key, v)?,
        }
        Some(())
    }

    fn defaults(&mut self, key: &str, v: &'a str) -> Option<()> {
        match key {
            "default_shape" => self.shape = kind(v, self.namespace)?,
            "default_linecolor" => self.line = color(v)?,
            "default_node_color" => self.fill = color(v)?,
            "default_group_color" => self.group = color(v)?,
            "default_textcolor" => self.text = color(v)?,
            "default_node_style" => self.dash = dash(v)?,
            "default_label_orientation" if v == "vertical" => self.vertical_text = true,
            _ => return None,
        }
        Some(())
    }
}

impl<'a> Block<'a> {
    pub(super) fn apply(
        &mut self,
        options: &[(&str, Option<&'a str>)],
        flowchart: bool,
    ) -> Option<()> {
        for &(k, v) in options {
            match (k, v) {
                ("stacked", None) => self.stacked = true,
                ("shape", Some(t)) => self.kind = kind(t, flowchart)?,
                ("numbered", Some(n)) => {
                    number(n, 0, 999)?;
                    self.number = Some(n);
                }
                ("rotate", Some(n)) => self.rotate = number(n, 0, 360)? % 360,
                (_, Some(v)) => self.set(k, v)?,
                _ => return None,
            }
        }
        (self.rotate % 90 == 0).then_some(())
    }

    fn set(&mut self, k: &str, v: &'a str) -> Option<()> {
        match k {
            "label" | "color" => self.node.set(k, v)?,
            "width" => self.width = Some(number(v, 40, 512)?),
            "height" => self.height = Some(number(v, 24, 256)?),
            "textcolor" => self.text = color(v)?,
            "linecolor" => self.outline = color(v)?,
            "style" => self.dash = dash(v)?,
            _ => return None,
        }
        Some(())
    }
}

impl<'a> Edge<'a> {
    pub(super) fn direction(&mut self, dir: &str) -> Option<()> {
        if matches!(dir, ">-" | "-<" | ">-<") {
            self.tip = Tip::Many;
            self.heads = (dir.starts_with('>'), dir.ends_with('<'));
            return Some(());
        }
        self.heads = match dir {
            "->" | "forward" => (false, true),
            "<-" | "back" => (true, false),
            "<->" | "both" => (true, true),
            "--" | "none" => (false, false),
            _ => return None,
        };
        Some(())
    }

    pub(super) fn set(&mut self, k: &str, v: Option<&'a str>) -> Option<()> {
        match (k, v) {
            ("folded", None) => self.folded = true,
            ("nofolded", None) => self.folded = false,
            ("thick", None) => self.thick = true,
            ("color", Some(c)) => self.color = color(c)?,
            ("label", Some(s)) => self.label = s,
            ("style", Some("none")) => self.hidden = true,
            ("style", Some(s)) => {
                self.hidden = false;
                self.dash = dash(s)?;
            }
            ("hstyle", Some(s)) => {
                self.tip = match s {
                    "generalization" => Tip::Generalization,
                    "composition" => Tip::Composition,
                    "aggregation" => Tip::Aggregation,
                    _ => return None,
                }
            }
            ("dir", Some(s)) => self.direction(s)?,
            _ => return None,
        }
        Some(())
    }
}
