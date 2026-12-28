use super::*;
mod groups;
mod parameters;
const STREAM: &str = include_str!("../../../../../../docs/examples/diagrams/stream.symbolator.v");
const CODEC: &str = include_str!("../../../../../../docs/examples/diagrams/codec.symbolator.vhdl");

const MODULE: &str = include_str!("../../../../../../docs/examples/diagrams/module.symbolator.v");
const ENTITY: &str =
    include_str!("../../../../../../docs/examples/diagrams/entity.symbolator.vhdl");
const COMPONENT: &str =
    include_str!("../../../../../../docs/examples/diagrams/component.symbolator.vhdl");

fn page(s: &str) -> Page {
    source::parse(s).unwrap().remove(0)
}

fn geometry(s: &str) -> Geometry {
    let output = clip_diagrams::diagram::render_fixture(Format::Symbolator, s, None).unwrap();
    let svg = clip_diagrams::diagram::retained::prepare_preview(&output.svg).unwrap();
    Geometry::from_tree(&svg.tree, "graph-")
}

fn verified(s: &str) {
    let ports = Ports::parse(s).unwrap();
    ports.verify(Some(&geometry(s))).unwrap();
}

#[test]
fn append_before_trailing_comments_and_reuse_existing_separator() {
    for comma in ["", ","] {
        let s = format!(
            "module example(\r\n  input wire clk{comma}\r\n  // reserved\r\n);\r\nendmodule"
        );
        let form = Form {
            name: "aux".into(),
            ..Default::default()
        };
        assert_eq!(
            page(&s).add(&s, &form, None).unwrap(),
            "module example(\r\n  input wire clk,\r\n  input wire aux\r\n  // reserved\r\n);\r\nendmodule"
        );
    }
    let s = "module example(\n  input wire clk, // active\n  output wire valid\n);\nendmodule";
    let form = Form {
        name: "aux".into(),
        ..Default::default()
    };
    assert_eq!(
        page(s).add(s, &form, Some(0)).unwrap(),
        s.replace("// active", "// active\n  input wire aux,")
    );
}

#[test]
fn preserves_parameterized_buses_and_groups() {
    for s in [MODULE, ENTITY, COMPONENT] {
        let page = page(s);
        let form = Form {
            name: "aux".into(),
            width: Width::Bits(8),
            ..Default::default()
        };
        let next = page.add(s, &form, None).unwrap();
        let added = source::parse(&next).unwrap().remove(0);
        assert_eq!(added.ports.len(), page.ports.len() + 1);
        assert_eq!(added.remove(&next, added.ports.len() - 1).unwrap(), s);
        verified(&next);
    }
}

#[test]
fn one_grouped_pin_changes_type_or_direction_independently() {
    let p = page(COMPONENT);
    let mut form = Form::read(COMPONENT, &p, Target::Pin(2));
    assert_eq!(form.width, Width::Parameter("WIDTH".into()));
    form.dir = Direction::Output;
    form.width = Width::Bits(8);
    let edit = p.edit(COMPONENT, 2, &form).unwrap();
    assert_eq!(edit,COMPONENT.replace("left_in, right_in : in std_logic_vector(WIDTH-1 downto 0)",
        "left_in : in std_logic_vector(WIDTH-1 downto 0);\n      right_in : out std_logic_vector(7 downto 0)"));
    verified(&edit);
    let swapped = p.exchange(COMPONENT, 1, 2).unwrap();
    assert_eq!(
        swapped,
        COMPONENT.replace("left_in, right_in", "right_in, left_in")
    );
    assert_eq!(
        p.remove(COMPONENT, 1).unwrap(),
        COMPONENT.replace("left_in, ", "")
    );
    let mut result = Form::read(COMPONENT, &p, Target::Pin(3));
    assert_eq!(result.width, Width::Computed);
    result.width = Width::Bits(2);
    assert!(p.edit(COMPONENT, 3, &result).is_none());
}

#[test]
fn resize_preserves_range_direction_and_verilog_group_siblings() {
    let s = "module first(input a, b, c, output wire signed [0:7] valid); endmodule";
    let p = page(s);
    let form = Form {
        name: "reset_n".into(),
        dir: Direction::Io,
        width: Width::Bits(4),
        ..Default::default()
    };
    assert_eq!(
        p.edit(s, 1, &form).unwrap(),
        s.replace(
            "input a, b, c",
            "input a,\n  inout [3:0] reset_n,\n  input c"
        )
    );
    let mut f = Form::read(s, &p, Target::Pin(3));
    f.width = Width::Bits(16);
    assert_eq!(p.edit(s, 3, &f).unwrap(), s.replace("0:7", "0:15"));
    let s = ENTITY.replace("3 downto 0", "0 to 3");
    let p = page(&s);
    let mut f = Form::read(&s, &p, Target::Pin(4));
    f.width = Width::Parameter("WIDTH".into());
    assert_eq!(
        p.edit(&s, 4, &f).unwrap(),
        s.replace("0 to 3", "0 to WIDTH-1")
    );
}

#[test]
fn cannot_rename_references_shadow_parameters_or_turn_output_regs_into_inputs() {
    let s = MODULE.replace("endmodule", "assign valid = enable; // reset_n\nendmodule");
    let p = page(&s);
    assert!(!p.ports[1].referenced);
    assert!(!p.can_remove(2));
    let mut f = Form::read(&s, &p, Target::Pin(2));
    f.name = "en".into();
    assert!(p.edit(&s, 2, &f).is_none());
    let mut f = Form::read(&s, &p, Target::Pin(4));
    f.dir = Direction::Input;
    assert!(p.edit(&s, 4, &f).is_none());
    for name in ["WIDTH", "input", "clk", "a b", "foo,bar", "valid"] {
        assert!(!p.valid_name(name, None));
    }
    assert!(!page(ENTITY).valid_name("ClK", Some(2)));
}

#[test]
fn headings_are_local_and_empty_sections_cannot_be_left_behind() {
    let p = page(MODULE);
    let s = p.divide(MODULE, 2, "Timing").unwrap();
    let q = page(&s);
    assert_eq!(q.sections.len(), 4);
    assert!(!q.can_remove(1));
    assert!(!q.can_remove(2));
    let section = &q.sections[2];
    assert_eq!(
        section.rename(&s, "Control B").unwrap(),
        s.replace("Timing", "Control B")
    );
    assert_eq!(section.merge(&s).unwrap(), MODULE);
    verified(&s);
}

#[test]
fn multiple_interfaces_same_names_different_positions_and_stale_directions() {
    let s = format!(
        "{MODULE}\n{}",
        MODULE.replace("packet_buffer", "audio_buffer")
    );
    let mut ports = Ports::parse(&s).unwrap();
    let geo = geometry(&s);
    ports.verify(Some(&geo)).unwrap();
    assert!(!ports.pages[1].ports[2].referenced);
    let mut selected = Form::read(&s, &ports.pages[1], Target::Pin(2));
    selected.name = "audio_en".into();
    let changed = ports.pages[1].edit(&s, 2, &selected).unwrap();
    assert!(changed.starts_with(MODULE));
    assert_eq!(changed.matches("audio_en").count(), 1);
    let a = &ports.pages[0].ports[2].id;
    let b = &ports.pages[1].ports[2].id;
    assert_ne!(geo.groups[a], geo.groups[b]);
    let mut view = View::default();
    ports.choose(1);
    ports.request(&mut view, "data_out");
    ports.choose(0);
    ports.restore(&s, &mut view);
    assert_eq!(ports.current, 1);
    assert_eq!(ports.selected, Some(Target::Pin(4)));
    let different = Ports::parse(&s.replace("input wire enable", "output wire enable")).unwrap();
    assert!(different.verify(Some(&geo)).is_err());
    assert!(ports.verify(None).is_err());
}

#[test]
fn each_section_needs_a_declaration() {
    let at_end = MODULE.replace("\n);", "\n  //# {{timing|Timing}}\n);");
    assert!(Ports::parse(&at_end).is_err());
    let empty = ENTITY.replace("--# {{data", "--# {{timing|Timing}}\n    --# {{data");
    assert!(Ports::parse(&empty).is_err());
}
