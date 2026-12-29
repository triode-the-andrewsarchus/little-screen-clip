//! Palette entries are also the whitelist for native insertions.
use super::{Circuit, Format, Node, Vec2, canvas, style, vec2};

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
    Send,
    Receive,
    Manual,
    Rule,
    Script,
    Inclusive,
    EventBased,
    Timer,
    MessageStart,
    MessageCatch,
    MessageThrow,
    MessageEnd,
    SignalCatch,
    SignalThrow,
    Pool,
    Lane,
    Subprocess,
    Box,
    Round,
    Oval,
    Diamond,
    Storage,
    Hexagon,
    Note,
    Actor,
    Data,
    Process,
    Step,
    Document,
    Triangle,
    Delay,
    ManualInput,
    Trapezoid,
    Cloud,
    Component,
    Package,
    Cube,
    Envelope,
    Text,
    Swimlane,
    Lifeline,
    Electrical(Circuit),
    Group,
    Class,
    UseCase,
    State,
}

use Kind::*;

pub(super) fn groups(f: Format) -> &'static [(&'static str, &'static [Kind])] {
    match f {
        Format::Bpmn => &[
            (
                "Flow",
                &[
                    Start,
                    Task,
                    User,
                    Service,
                    Decision,
                    Parallel,
                    Intermediate,
                    End,
                ],
            ),
            (
                "Tasks",
                &[User, Service, Manual, Script, Rule, Send, Receive],
            ),
            ("Gateways", &[Decision, Parallel, Inclusive, EventBased]),
            (
                "Events",
                &[
                    Timer,
                    MessageStart,
                    MessageCatch,
                    MessageThrow,
                    MessageEnd,
                    SignalCatch,
                    SignalThrow,
                ],
            ),
        ],
        Format::Drawio => &[
            (
                "Basic",
                &[Round, Box, Oval, Diamond, Storage, Hexagon, Note, Actor],
            ),
            (
                "Flowchart",
                &[
                    Data,
                    Process,
                    Document,
                    Step,
                    Delay,
                    ManualInput,
                    Trapezoid,
                    Triangle,
                ],
            ),
            (
                "Systems",
                &[
                    Swimlane, Group, Cloud, Component, Package, Cube, Envelope, Text,
                ],
            ),
            (
                "Circuit",
                &[
                    Electrical(Circuit::Resistor),
                    Electrical(Circuit::IecResistor),
                    Electrical(Circuit::Battery),
                    Electrical(Circuit::And),
                    Electrical(Circuit::Or),
                    Electrical(Circuit::InverterContact),
                ],
            ),
        ],
        _ => &[("UML", &[Class, Actor, UseCase, Note, State, Package, Text])],
    }
}

pub(super) fn palette(f: Format) -> impl Iterator<Item = Kind> {
    groups(f)
        .iter()
        .flat_map(|(_, items)| items.iter().copied())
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
            Manual => "Manual",
            Script => "Script",
            Rule => "Rule",
            Send => "Send",
            Receive => "Receive",
            Inclusive => "Inclusive",
            EventBased => "Event-based",
            Timer => "Timer",
            MessageStart => "Start mail",
            MessageCatch => "Catch mail",
            MessageThrow => "Send mail",
            MessageEnd => "End mail",
            SignalCatch => "Catch signal",
            SignalThrow => "Emit signal",
            Lane => "Lane",
            Pool => "Pool",
            Subprocess => "Subprocess",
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
            Data => "Data",
            Process => "Process",
            Step => "Step",
            Document => "Document",
            Triangle => "Triangle",
            Delay => "Delay",
            ManualInput => "Input",
            Trapezoid => "Operation",
            Cloud => "Cloud",
            Component => "Component",
            Cube => "Cube",
            Envelope => "Message",
            Swimlane => "Swimlane",
            Lifeline => "Lifeline",
            Electrical(Circuit::Resistor) => "Resistor",
            Electrical(Circuit::IecResistor) => "IEC resistor",
            Electrical(Circuit::Battery) => "Cell",
            Electrical(Circuit::And) => "AND",
            Electrical(Circuit::Or) => "OR",
            Electrical(Circuit::InverterContact) => "Inversion",
            Group => "Group",
        }
    }

    pub fn size(self) -> Vec2 {
        match self {
            k if k.event() => Vec2::splat(36.),
            k if k.gateway() => Vec2::splat(50.),
            k if k.task() => vec2(120., 80.),
            Diamond | Triangle => vec2(100., 76.),
            Storage | Cube => vec2(100., 86.),
            Actor => vec2(80., 110.),
            Class | Package | Cloud => vec2(170., 100.),
            Swimlane | Group => vec2(340., 180.),
            Lifeline => vec2(100., 300.),
            Text => vec2(110., 32.),
            Electrical(Circuit::Resistor | Circuit::IecResistor) => vec2(100., 20.),
            Electrical(Circuit::InverterContact) => Vec2::splat(12.),
            Electrical(_) => vec2(100., 60.),
            _ => vec2(140., 64.),
        }
    }

    pub fn task(self) -> bool {
        matches!(
            self,
            Task | User | Service | Manual | Script | Rule | Send | Receive
        )
    }
    pub fn event(self) -> bool {
        self.tag().ends_with("Event")
    }
    pub fn gateway(self) -> bool {
        matches!(self, Parallel | Decision | Inclusive | EventBased)
    }
    pub fn starts(self) -> bool {
        matches!(self, Start | MessageStart)
    }
    pub fn ends(self) -> bool {
        matches!(self, End | MessageEnd)
    }
    pub fn fixed_ratio(self) -> bool {
        self.event() || self.gateway()
    }
    pub fn symbol(self) -> canvas::Shape {
        match self {
            k if k.event() => canvas::Shape::Ellipse,
            k if k.gateway() => canvas::Shape::Diamond,
            k if k.task() => canvas::Shape::Round,
            Oval | UseCase => canvas::Shape::Ellipse,
            Diamond => canvas::Shape::Diamond,
            Round | State => canvas::Shape::Round,
            Storage => canvas::Shape::Storage,
            _ => canvas::Shape::Box,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Start | MessageStart => "startEvent",
            Task => "task",
            User => "userTask",
            Service => "serviceTask",
            Manual => "manualTask",
            Script => "scriptTask",
            Rule => "businessRuleTask",
            Send => "sendTask",
            Receive => "receiveTask",
            Decision => "exclusiveGateway",
            Parallel => "parallelGateway",
            Inclusive => "inclusiveGateway",
            EventBased => "eventBasedGateway",
            Intermediate | MessageThrow | SignalThrow => "intermediateThrowEvent",
            MessageCatch | SignalCatch | Timer => "intermediateCatchEvent",
            End | MessageEnd => "endEvent",
            Pool => "participant",
            Lane => "lane",
            Subprocess => "subProcess",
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

    pub fn definition(self) -> Option<&'static str> {
        match self {
            MessageStart | MessageCatch | MessageThrow | MessageEnd => {
                Some("messageEventDefinition")
            }
            SignalCatch | SignalThrow => Some("signalEventDefinition"),
            Timer => Some("timerEventDefinition"),
            _ => None,
        }
    }

    pub fn bpmn(n: Node) -> Self {
        let tag = n.tag_name().name();
        match tag {
            "participant" => Pool,
            "lane" => Lane,
            "group" => Group,
            "subProcess" => Subprocess,
            _ => {
                let def = n
                    .children()
                    .find(|v| v.tag_name().name().ends_with("EventDefinition"))
                    .map(|v| v.tag_name().name());
                palette(Format::Bpmn)
                    .find(|k| k.tag() == tag && k.definition() == def)
                    .unwrap_or_else(|| Self::from_tag(Format::Bpmn, tag))
            }
        }
    }

    pub fn from_tag(f: Format, name: &str) -> Self {
        palette(f)
            .find(|k| k.tag() == name && k.definition().is_none())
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

    pub fn mx_token(self) -> String {
        match self {
            Electrical(symbol) => {
                return format!(
                    "shape={};verticalLabelPosition=bottom;verticalAlign=top",
                    symbol.name()
                );
            }
            Round => "rounded=1",
            Oval => "ellipse",
            Diamond => "rhombus",
            Storage => "shape=cylinder",
            Note => "shape=note",
            Hexagon => "shape=hexagon",
            Actor => "shape=umlActor",
            Package => "shape=folder",
            Data => "shape=parallelogram",
            Process => "shape=process",
            Document => "shape=document",
            Step => "shape=step",
            Delay => "shape=delay",
            ManualInput => "shape=manualInput",
            Trapezoid => "shape=trapezoid",
            Triangle => "shape=triangle",
            Cloud => "shape=cloud",
            Component => "shape=component",
            Cube => "shape=cube",
            Envelope => "shape=message",
            Text => "text",
            Swimlane => "swimlane;startSize=32",
            Lifeline => "shape=umlLifeline;perimeter=lifelinePerimeter",
            Group => "group",
            _ => "rounded=0",
        }
        .to_owned()
    }

    pub fn from_mx(style: &str) -> Self {
        let mut shape = Box;
        for item in style.split(';') {
            let name = item.trim().strip_prefix("shape=").unwrap_or(item.trim());
            if name.contains('=') {
                continue;
            }
            if let Some(found) = Self::mx_alias(name) {
                shape = found;
            }
        }
        if shape == Box && style::mx(style, "rounded") == Some("1") {
            Round
        } else {
            shape
        }
    }
    pub fn mx_alias(name: &str) -> Option<Self> {
        if let Some(symbol) = Circuit::from_name(name) {
            return Some(Electrical(symbol));
        }
        let name = name
            .strip_prefix("mxgraph.flowchart.")
            .unwrap_or(name)
            .to_ascii_lowercase();
        Some(match name.as_str() {
            "rectangle" | "box" => Box,
            "ellipse" | "oval" | "circle" | "terminator" => Oval,
            "rhombus" | "diamond" | "decision" => Diamond,
            "cylinder" | "cylinder2" | "cylinder3" | "database" => Storage,
            "hexagon" => Hexagon,
            "umlactor" | "actor" => Actor,
            "note" => Note,
            "folder" | "umlpackage" | "package" => Package,
            "parallelogram" | "data" | "input_output" => Data,
            "process" | "subprocess" | "predefined_process" => Process,
            "document" => Document,
            "step" => Step,
            "delay" => Delay,
            "manualinput" | "manual_input" => ManualInput,
            "trapezoid" | "manual_operation" => Trapezoid,
            "triangle" => Triangle,
            "cloud" => Cloud,
            "component" => Component,
            "cube" => Cube,
            "envelope" | "message" => Envelope,
            "text" => Text,
            "swimlane" | "table" | "tablerow" => Swimlane,
            "umllifeline" | "lifeline" => Lifeline,
            "group" => Group,
            _ => return None,
        })
    }

    pub fn initial(self) -> &'static str {
        match self {
            Class => "New class\n--\n--",
            Task | User | Service => "New task",
            Decision => "Decision?",
            Parallel | Inclusive | EventBased | Group | Envelope | Electrical(_) => "",
            Oval | Round | Box => "New step",
            _ => self.title(),
        }
    }
    pub fn external(self) -> bool {
        self.fixed_ratio() || matches!(self, Actor | Electrical(_))
    }
}
