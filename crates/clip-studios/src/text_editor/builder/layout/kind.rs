use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Start,
    Task,
    User,
    Service,
    Decision,
    Parallel,
    Intermediate,
    End,
    Box,
    Round,
    Oval,
    Diamond,
    Storage,
    Hexagon,
    Note,
    Actor,
    Class,
    UseCase,
    State,
    Package,
    Text,
}

use Kind::*;
pub(super) fn palette(f: Format) -> &'static [Kind] {
    match f {
        Format::Bpmn => &[
            Start,
            Task,
            User,
            Service,
            Decision,
            Parallel,
            Intermediate,
            End,
        ],
        Format::Drawio => &[Round, Box, Oval, Diamond, Storage, Hexagon, Note, Actor],
        _ => &[Class, Actor, UseCase, Note, State, Package, Text],
    }
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Start => "Start",
            Task => "Task",
            User => "User task",
            Service => "Service",
            Decision => "Decision",
            Parallel => "Parallel",
            Intermediate => "Event",
            End => "End",
            Box => "Box",
            Round => "Rounded",
            Oval => "Ellipse",
            Diamond => "Diamond",
            Storage => "Storage",
            Hexagon => "Hexagon",
            Note => "Note",
            Actor => "Actor",
            Class => "Class",
            UseCase => "Use case",
            State => "State",
            Package => "Package",
            Text => "Text",
        }
    }

    pub fn size(self) -> Vec2 {
        match self {
            Start | Intermediate | End => Vec2::splat(36.),
            Parallel | Decision => Vec2::splat(50.),
            Task | User | Service => vec2(120., 80.),
            Diamond => vec2(100., 76.),
            Storage => vec2(100., 86.),
            Actor => vec2(80., 110.),
            Class | Package => vec2(170., 100.),
            _ => vec2(140., 64.),
        }
    }
    pub fn fixed_ratio(self) -> bool {
        matches!(self, Start | Intermediate | End | Decision | Parallel)
    }
    pub fn symbol(self) -> canvas::Shape {
        match self {
            Start | Intermediate | End | Oval | UseCase => canvas::Shape::Ellipse,
            Decision | Parallel | Diamond => canvas::Shape::Diamond,
            Task | User | Service | Round | State => canvas::Shape::Round,
            Storage => canvas::Shape::Storage,
            _ => canvas::Shape::Box,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Start => "startEvent",
            Task => "task",
            User => "userTask",
            Service => "serviceTask",
            Decision => "exclusiveGateway",
            Parallel => "parallelGateway",
            Intermediate => "intermediateThrowEvent",
            End => "endEvent",
            Class => "UMLClass",
            Note => "UMLNote",
            Actor => "UMLActor",
            UseCase => "UMLUseCase",
            State => "UMLState",
            Package => "UMLPackage",
            Text => "Text",
            _ => "",
        }
    }
    pub fn from_tag(f: Format, name: &str) -> Self {
        palette(f)
            .iter()
            .copied()
            .find(|k| k.tag() == name)
            .unwrap_or_else(|| {
                if name.ends_with("Event") {
                    Intermediate
                } else if name.ends_with("Gateway") {
                    Diamond
                } else if name.ends_with("Task") {
                    Task
                } else {
                    Box
                }
            })
    }

    pub fn mx_token(self) -> &'static str {
        match self {
            Round => "rounded=1",
            Oval => "ellipse",
            Diamond => "rhombus",
            Storage => "shape=cylinder",
            Note => "shape=note",
            Hexagon => "shape=hexagon",
            Actor => "shape=umlActor",
            _ => "rounded=0",
        }
    }

    pub fn from_mx(style: &str) -> Self {
        let mut shape = Box;
        for item in style.split(';') {
            match item.strip_prefix("shape=").unwrap_or(item) {
                "ellipse" | "oval" | "circle" => shape = Oval,
                "rhombus" | "diamond" => shape = Diamond,
                "cylinder" | "cylinder2" | "cylinder3" | "database" => shape = Storage,
                "hexagon" => shape = Hexagon,
                "umlActor" | "actor" => shape = Actor,
                "note" => shape = Note,
                "rounded=1" if shape == Box => shape = Round,
                _ => {}
            }
        }
        shape
    }

    pub fn initial(self) -> &'static str {
        match self {
            Class => "New class\n--\n--",
            Task | User | Service => "New task",
            Decision => "Decision?",
            Parallel => "",
            Oval | Round | Box => "New step",
            _ => self.title(),
        }
    }
    pub fn external(self) -> bool {
        self.fixed_ratio() || matches!(self, Actor)
    }
}
