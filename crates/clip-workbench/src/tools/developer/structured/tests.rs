use super::*;
use serde_json::json;

fn side(format: usize, definition: &str) -> Side {
    Side {
        format,
        definition: definition.into(),
        bytes: true,
        ..Default::default()
    }
}
fn run(text: &str, from: Side, to: Side) -> Result<String> {
    convert(
        Request {
            text: text.into(),
            from,
            to,
            compact: true,
        },
        &AtomicBool::new(false),
    )?
    .text
}
fn check_wire(side: Side, expected: &str, v: Value) {
    let actual = run(&v.to_string(), Side::default(), side.clone()).unwrap();
    assert_eq!(actual, expected);
    let decoded = run(expected, side, Side::default()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&decoded).unwrap(), v);
}

#[test]
fn preserves_csv_quoting() {
    let csv = Side {
        format: 4,
        ..Default::default()
    };
    assert!(
        run("name,tags\nAda,\"x,y\"\n", csv.clone(), csv)
            .unwrap()
            .contains("\"x,y\"")
    );
}

#[test]
fn matches_protoc_with_nonsequential_tags_zigzag_packed_and_bytes() {
    let proto = r#"syntax="proto3"; message Packet { uint32 id=1; string label=2; sint32 delta=5; repeated fixed32 items=7; bytes blob=16; }"#;
    check_wire(
        side(PROTO, proto),
        "0896011202486928093a08140000001700000082010378797a",
        json!({"id":150,"label":"Hi","delta":-5,"items":[20,23],"blob":"eHl6"}),
    );
}

#[test]
fn matches_capnp_reference_including_layout_holes_and_pointer_fields() {
    let def = r#"@0xefac2215e85c3ada;
struct Packet {
  kind @0 :UInt8;
  count @1 :UInt32;
  valid @2 :Bool;
  delta @3 :Int16;
  label @4 :Text;
  samples @5 :List(Int32);
  blob @6 :Data;
  nested @7 :Point;
}
struct Point { x @0 :Float32; y @1 :Float64; }"#;
    let value = json!({"kind":4,"count":150,"valid":true,"delta":-8,"label":"Hi","samples":[-2,5],"blob":"8AI=","nested":{"x":1.25,"y":-1.5}});
    // Generated independently by pycapnp, both normal and packed stream framing.
    let mut input = side(CAPNP, def);
    check_wire(
        input.clone(),
        "000000000b00000000000000010004000401f8ff960000000d0000001a0000000d000000140000000d000000120000000c000000020000004869000000000000feffffff05000000f0020000000000000000a03f00000000000000000000f8bf",
        value.clone(),
    );
    input.packed = true;
    check_wire(
        input,
        "100b5001041f0401f8ff96110d1a110d14110d12110c020348691ffeffffff0503f0020ca03fc0f8bf",
        value,
    );
}

#[test]
fn capnp_lists_and_out_of_order_declarations() {
    let input = side(
        CAPNP,
        "struct A { tags @2 :List(Text); flags @0 :List(Bool); bins @1 :List(Data); }",
    );
    let value = json!({"tags":["one","🍀"],"flags":[false,true,true],"bins":["AA==","aGk="]});
    let wire = run(&value.to_string(), Side::default(), input.clone()).unwrap();
    check_wire(input, &wire, value);
}

#[test]
fn c_alignment_endian_and_exact_lengths() {
    let mut input = side(
        C,
        "struct Packet { uint8_t id; uint32_t count; signed char delta; };",
    );
    let data = json!({"id":7,"count":16909060,"delta":-2});
    check_wire(input.clone(), "0700000004030201fe000000", data.clone());
    assert!(run("0701020304fe", input.clone(), Side::default()).is_err());
    input.packed = true;
    input.big = true;
    check_wire(input, "0701020304fe", data);
}

#[test]
fn c_typedef_array_and_nested_records() {
    let input = side(
        C,
        "#include <stdint.h>\n/* header */ typedef struct { short x,y; } Point;
        struct Packet { char name[5]; // text\n Point pos; int16_t samples[2]; };",
    );
    let value = json!({"name":"Hi","pos":{"x":1,"y":-1},"samples":[-128,127]});
    check_wire(input, "4869000000000100ffff80ff7f00", value);
}

#[test]
fn binary_transcoding_keeps_a_record_and_base64_can_be_reused() {
    let mut proto = side(PROTO, "message Packet { uint32 id = 1; }");
    proto.base64 = true;
    let c = side(C, DEFINITIONS[2]);
    let capnp = side(CAPNP, DEFINITIONS[0]);
    let raw = run("CJYB", proto.clone(), c.clone()).unwrap();
    assert_eq!(raw, "96000000");
    let raw = run(&raw, c, capnp.clone()).unwrap();
    assert_eq!(run(&raw, capnp.clone(), proto.clone()).unwrap(), "CJYB");
    let mut req = Request {
        from: capnp,
        to: proto,
        text: raw,
        ..Default::default()
    };
    req.use_output("CJYB");
    req.to = Side::default();
    let out = convert(req, &AtomicBool::new(false)).unwrap();
    assert_eq!(out.value, json!({"id":150}));
}

#[test]
fn definitions_translate_types_and_do_not_invent_payloads() {
    let source = Side {
        format: C,
        definition: "struct Packet { unsigned char user_id; int16_t sizes[3]; char name[12]; };"
            .into(),
        ..Default::default()
    };
    let cap = run(
        "",
        source.clone(),
        Side {
            format: CAPNP,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(cap.contains("userId @0 :UInt8;") && cap.contains("sizes @1 :List(Int16);"));
    let proto = run(
        "",
        source.clone(),
        Side {
            format: PROTO,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(proto.contains("repeated int32 sizes = 2;") && proto.contains("string name = 3;"));
    let template = run("", source.clone(), Side::default()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&template).unwrap(),
        json!({"user_id":0,"sizes":[0,0,0],"name":""})
    );
    assert!(run("", source, side(PROTO, &proto)).is_err());
}

#[test]
fn inferred_definitions_can_encode_their_source() {
    let value = json!({"count":3,"label":"abc","valid":true,"info":{"delta":-4}});
    for format in [C, PROTO, CAPNP] {
        let def = run(
            &value.to_string(),
            Side::default(),
            Side {
                format,
                ..Default::default()
            },
        )
        .unwrap();
        let input = side(format, &def);
        let wire = run(&value.to_string(), Side::default(), input.clone()).unwrap();
        check_wire(input, &wire, value.clone());
    }
}

#[test]
fn ambiguous_or_unsupported_schemas_are_rejected() {
    for (format, bad) in [
        (C, "struct S { union { int i; float f; } payload; };"),
        (C, "struct S { char *p; };"),
        (C, "struct S { int bits:4; };"),
        (C, "struct S { uint8_t data[]; };"),
        (C, "struct S { int x[100000000]; };"),
        (C, "#pragma pack(1)\nstruct S { int x; };"),
        (
            PROTO,
            "message A { oneof test { int32 id=1; string name=2; } }",
        ),
        (PROTO, "message A { A child = 1; }"),
        (
            PROTO,
            r#"syntax="proto3"; import "input.proto"; message A {}"#,
        ),
        (CAPNP, "struct A { x @1 :Text; }"),
        (CAPNP, "struct A { x @0 :UInt8 = 5; }"),
        (CAPNP, "struct A { a @0 :A; }"),
    ] {
        assert!(
            schema::Schema::parse(bad, format).is_err(),
            "accepted {bad}"
        );
    }
}

#[test]
fn invalid_values_and_malformed_messages_fail() {
    let c = side(C, "struct Data { uint8_t x; };");
    for bad in [
        r#"{"x":256}"#,
        r#"{"x":-1}"#,
        r#"{"x":1.5}"#,
        r#"{"x":1,"y":1}"#,
        "{}",
    ] {
        assert!(run(bad, Side::default(), c.clone()).is_err(), "{bad}");
    }
    for (format, bytes) in [
        (C, "zz"),
        (PROTO, "109601"),
        (PROTO, "08ff"),
        (CAPNP, "00000000ffffffff"),
        (CAPNP, "00000000010000000000000000000000ff"),
    ] {
        assert!(
            run(
                bytes,
                side(format, DEFINITIONS[format - CAPNP]),
                Side::default()
            )
            .is_err()
        );
    }
}

#[test]
fn built_in_examples_are_real_messages() {
    for format in [C, PROTO, CAPNP] {
        for packed in [false, true] {
            let mut req = Request {
                from: Side {
                    format,
                    bytes: true,
                    packed,
                    base64: packed,
                    big: packed,
                    ..Default::default()
                },
                ..Default::default()
            };
            req.example();
            assert_eq!(
                convert(req, &AtomicBool::new(false)).unwrap().value,
                json!({"id":150})
            );
        }
    }
}
#[test]
fn simple_records_from_every_document_format_encode_as_protobuf() {
    let proto = side(PROTO, "message Flags { uint32 id=1; bool enabled=2; }");
    for (format, text) in [
        r#"{"id":150,"enabled":true}"#,
        "id: 150\nenabled: true",
        "id = 150\nenabled = true",
        "<flags><id>150</id><enabled>true</enabled></flags>",
        "id,enabled\n150,true",
    ]
    .into_iter()
    .enumerate()
    {
        let from = Side {
            format,
            ..Default::default()
        };
        assert_eq!(
            run(text, from, proto.clone()).unwrap(),
            "0896011001",
            "{text}"
        );
    }
}

#[test]
fn reuse_template_keeps_original_wire_tags_for_editing() {
    let mut req = Request {
        from: Side {
            format: PROTO,
            definition: "message Packet { uint32 id=7; }".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let template = convert(req.clone(), &AtomicBool::new(false))
        .unwrap()
        .text
        .unwrap();
    req.use_output(&template);
    assert_eq!(req.from.format, 0);
    assert!(req.to.binary());
    req.text = r#"{"id":150}"#.into();
    assert_eq!(
        convert(req, &AtomicBool::new(false)).unwrap().text.unwrap(),
        "389601"
    );
}

#[test]
fn generated_capnp_names_accept_original_spelling_without_merging_keys() {
    let source = r#"{"user_id":150,"tags":["a","long"]}"#;
    let def = run(
        source,
        Side::default(),
        Side {
            format: CAPNP,
            ..Default::default()
        },
    )
    .unwrap();
    let target = side(CAPNP, &def);
    let wire = run(source, Side::default(), target.clone()).unwrap();
    check_wire(
        target.clone(),
        &wire,
        json!({"userId":150,"tags":["a","long"]}),
    );
    assert!(run(r#"{"user_id":1,"userId":2}"#, Side::default(), target).is_err());
}
