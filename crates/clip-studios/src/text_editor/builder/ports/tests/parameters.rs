use super::*;

#[test]
fn rename_touches_each_range_once_and_leaves_the_other_component_alone() {
    let source = CODEC
        .replacen("SAMPLE_BITS-1", "sample_bits-1", 1)
        .replacen(
            "left_in,",
            "-- SAMPLE_BITS stays in this note\n      left_in,",
            1,
        );
    let p = page(&source);
    assert_eq!(p.dependents(0).collect::<Vec<_>>(), [2, 3, 4]);
    assert_eq!(p.params[0].bindings.len(), 2);
    assert_eq!(p.groups[2].resolved(&source, &p, None), Some(16));
    assert_eq!(p.groups[3].resolved(&source, &p, None), Some(17));
    let mut form = Form::read(&source, &p, Target::Parameter(0));
    form.name = "AUDIO_BITS".into();
    form.value = "24".into();
    let edits = p.parameter_changes(&source, 0, &form).unwrap();
    let next = patches(&source, edits);
    assert_eq!(
        next,
        source
            .replacen(
                "SAMPLE_BITS : positive := 16",
                "AUDIO_BITS : positive := 24",
                1
            )
            .replace("sample_bits-1", "AUDIO_BITS-1")
            .replace("SAMPLE_BITS downto", "AUDIO_BITS downto")
    );
    assert_eq!(
        page(&next).groups[2].resolved(&next, &page(&next), None),
        Some(24)
    );
    verified(&next);
}

#[test]
fn unknown_references_and_shared_defaults_prevent_unsafe_edits() {
    let s = STREAM.replace("endmodule", "wire [DATA_WIDTH-1:0] internal;\nendmodule");
    let p = page(&s);
    let mut form = Form::read(&s, &p, Target::Parameter(0));
    form.name = "REPLACED".into();
    assert!(p.parameter_changes(&s, 0, &form).is_err());
    assert!(p.remove_parameter(&s, 0).is_none());
    let mut other = Form::read(&s, &p, Target::Parameter(1));
    for name in ["DATA_WIDTH", "clk", "wire", "3bits", "not legal"] {
        other.name = name.into();
        assert!(p.parameter_changes(&s, 1, &other).is_err());
    }
    let s = ENTITY.replace("WIDTH : positive", "WIDTH, OTHER : positive");
    let p = page(&s);
    assert_eq!(p.params.len(), 2);
    assert!(p.remove_parameter(&s, 1).is_none());
    let mut group = Form::read(&s, &p, Target::Parameter(0));
    group.value = "4".into();
    assert!(p.parameter_changes(&s, 0, &group).is_err());
}

#[test]
fn defaults_keep_authored_expressions_and_validate_decimal_edits() {
    for source in [ENTITY, MODULE] {
        let p = page(source);
        let mut form = Form::read(source, &p, Target::Parameter(0));
        for invalid in [
            "0",
            "00",
            "-1",
            "+1",
            "4; input",
            "0x4",
            "3.0",
            "4294967296",
        ] {
            form.value = invalid.into();
            assert!(p.parameter_changes(source, 0, &form).is_err());
        }
        form.value = "12".into();
        let edits = p.parameter_changes(source, 0, &form).unwrap();
        assert_eq!(patches(source, edits), source.replace("= 8", "= 12"));
    }
    let s = MODULE.replace("= 8", "= 2 * 4");
    let p = page(&s);
    let mut form = Form::read(&s, &p, Target::Parameter(0));
    form.value = "12".into();
    assert!(p.parameter_changes(&s, 0, &form).is_err());
    assert_eq!(p.groups[3].resolved(&s, &p, None), None);
}

#[test]
fn new_clause_and_link_to_pin_are_one_proposal() {
    let verilog = "module top(input wire [7:0] payload); endmodule";
    let vhdl = ENTITY
        .replace("  generic (\n    WIDTH : positive := 8\n  );\n", "")
        .replace("WIDTH-1", "7");
    let form = Form {
        name: "BITS".into(),
        value: "8".into(),
        link: Some(0),
        ..Form::default()
    };
    let inserted = page(verilog).add_parameter(verilog, &form).unwrap();
    assert_eq!(
        inserted,
        "module top #(parameter BITS = 8) (input wire [BITS-1:0] payload); endmodule"
    );
    verified(&inserted);
    let inserted = page(&vhdl)
        .add_parameter(
            &vhdl,
            &Form {
                link: Some(3),
                ..form
            },
        )
        .unwrap();
    assert_eq!(
        inserted,
        vhdl.replace("port (", "generic (BITS : positive := 8);\n  port (")
            .replace("7 downto", "BITS-1 downto")
    );
    verified(&inserted);
}

#[test]
fn removing_an_unused_parameter_keeps_neighboring_comments_and_separator() {
    for source in [STREAM, ENTITY] {
        let s = source.replace('\n', "\r\n");
        let form = Form {
            name: "FUTURE".into(),
            value: "9".into(),
            ..Form::default()
        };
        let inserted = page(&s).add_parameter(&s, &form).unwrap();
        let p = page(&inserted);
        assert_eq!(
            p.remove_parameter(&inserted, p.params.len() - 1).unwrap(),
            s
        );
        assert!(!inserted.replace("\r\n", "").contains('\n'));
    }
    let s = MODULE.replace("WIDTH-1", "7");
    let next = page(&s).remove_parameter(&s, 0).unwrap();
    assert_eq!(next, s.replace("#(parameter WIDTH = 8)", ""));
    verified(&next);
    let commented = s.replace("WIDTH =", "WIDTH /* externally configured */ =");
    assert!(page(&commented).remove_parameter(&commented, 0).is_none());
}

#[test]
fn nonzero_lower_index_and_range_direction_survive_width_edits() {
    let ascending = MODULE.replace("[3:0]", "[4 : 7]");
    let p = page(&ascending);
    let mut form = Form::read(&ascending, &p, Target::Pin(5));
    assert_eq!(form.width, Width::Bits(4));
    form.width = Width::Bits(16);
    let next = p.edit(&ascending, 5, &form).unwrap();
    assert_eq!(next, ascending.replace("[4 : 7]", "[4 : 19]"));
    assert_eq!(
        p.flip(&ascending, 5).unwrap(),
        ascending.replace("[4 : 7]", "[7 : 4]")
    );
    form.width = Width::Parameter("WIDTH".into());
    let linked = p.edit(&ascending, 5, &form).unwrap();
    assert_eq!(linked, ascending.replace("[4 : 7]", "[4 : WIDTH+3]"));
    assert_eq!(
        page(&linked).groups[5].resolved(&linked, &page(&linked), None),
        Some(8)
    );
    let p = source::parse(CODEC).unwrap().remove(1);
    let next = p.flip(CODEC, 2).unwrap();
    assert_eq!(
        next,
        CODEC.replace("0 to SAMPLE_BITS-1", "SAMPLE_BITS-1 downto 0")
    );
    verified(&next);
}
#[test]
fn proposed_values_preview_only_the_bound_width_and_cancel_discards_the_projection() {
    let mut ports = Ports::parse(STREAM).unwrap();
    ports.select(STREAM, Some(Target::Parameter(0)));
    ports.form.value = "24".into();
    let bits = |ports: &Ports, i: usize| {
        ports.page().groups[i].resolved(STREAM, ports.page(), ports.preview(STREAM))
    };
    assert_eq!(bits(&ports, 2), Some(24));
    assert_eq!(bits(&ports, 3), Some(4));
    ports.form.value = "0".into();
    assert_eq!(bits(&ports, 2), Some(16));
    ports.cancel();
    assert_eq!(ports.preview(STREAM), None);
    let s = MODULE.replace("= 8", r#"= "data""#);
    assert!(!page(&s).params[0].allows_width(&s));
}

#[test]
fn deletion_keeps_text_between_the_name_and_separator() {
    let s = MODULE.replace("reset_n,", "reset_n /* metadata */,");
    let removed = page(&s).remove(&s, 1).unwrap();
    assert!(removed.contains("/* metadata */"));
    assert_eq!(page(&removed).ports[1].name, "enable");
}
