use super::*;
use crate::tools::hardware::keys::formats::{export_custom_json, import_auto};

// QMK sofle/rev1 LAYOUT has four full rows per half. The five left
// and right thumbs occupy columns 0 through 4, with encoder presses
// at column 5. Matrix rows 5..10 belong to the right half.
const SOFLE_ORDER: [[usize; 2]; 60] = [
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [0, 4],
    [0, 5],
    [5, 5],
    [5, 4],
    [5, 3],
    [5, 2],
    [5, 1],
    [5, 0],
    [1, 0],
    [1, 1],
    [1, 2],
    [1, 3],
    [1, 4],
    [1, 5],
    [6, 5],
    [6, 4],
    [6, 3],
    [6, 2],
    [6, 1],
    [6, 0],
    [2, 0],
    [2, 1],
    [2, 2],
    [2, 3],
    [2, 4],
    [2, 5],
    [7, 5],
    [7, 4],
    [7, 3],
    [7, 2],
    [7, 1],
    [7, 0],
    [3, 0],
    [3, 1],
    [3, 2],
    [3, 3],
    [3, 4],
    [3, 5],
    [4, 5],
    [9, 5],
    [8, 5],
    [8, 4],
    [8, 3],
    [8, 2],
    [8, 1],
    [8, 0],
    [4, 0],
    [4, 1],
    [4, 2],
    [4, 3],
    [4, 4],
    [9, 4],
    [9, 3],
    [9, 2],
    [9, 1],
    [9, 0],
];

fn sofle_backup() -> Value {
    let layout = vec![
        (0..10)
            .map(|row| (0..6).map(|col| 4 + row * 6 + col).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        (0..10)
            .map(|row| (0..6).map(|col| 64 + row * 6 + col).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
    ];
    json!({
        "version": 1,
        "uid": 15294813508845264033_u64,
        "layout": layout,
        "encoder_layout": [
            [["KC_VOLU", "KC_VOLD"], ["KC_PGDOWN", "KC_PGUP"]],
            [["KC_C", "KC_D"], ["KC_RIGHT", "KC_LEFT"]]
        ],
        "layout_options": 3,
        "vial_protocol": 6,
        "via_protocol": 9,
        "macro": [[], [["text", "hello"], ["tap", "KC_ENT", "KC_TAB"]]],
        "tap_dance": [["KC_NO", "KC_NO", "KC_NO", "KC_NO", 0], ["KC_Q", "KC_ESC", "KC_TAB", "KC_NO", 185]],
        "combo": [["KC_NO", "KC_NO", "KC_NO", "KC_NO", "KC_NO"]],
        "key_override": [{"trigger": "KC_BSPC", "replacement": "KC_DEL", "layers": 7,
            "trigger_mods": 2, "negative_mod_mask": 4, "suppressed_mods": 2, "options": 151}],
        "alt_repeat_key": [{"keycode": "KC_O", "alt_keycode": "KC_E", "allowed_mods": 1, "options": 8}],
        "settings": {"6": 35},
    })
}

fn open(filename: &str, backup: &Value) -> Box<KeymapDoc> {
    let ImportOutcome::Keymap(doc, _) =
        import_auto(filename, &backup.to_string(), &BoardId::Ansi104.build()).unwrap()
    else {
        panic!("expected a Vial keymap")
    };
    doc
}

#[test]
fn sofle_restore_uses_firmware_addresses_and_both_encoder_directions() {
    let source = sofle_backup();
    let mut doc = open("sofle.vil", &source);
    assert_eq!(doc.board.id, Some(BoardId::Sofle));
    for (i, layer) in doc.layers.iter().enumerate() {
        let expected = SOFLE_ORDER.map(|[r, c]| format!("0x{:04x}", 4 + i * 60 + r * 6 + c));
        assert_eq!(
            layer
                .bindings
                .iter()
                .map(Binding::to_qmk)
                .collect::<Vec<_>>(),
            expected
        );
    }
    assert_eq!(doc.layers[0].encoders[0].cw.to_qmk(), "KC_VOLU");
    assert_eq!(doc.layers[0].encoders[0].ccw.to_qmk(), "KC_VOLD");
    assert_eq!(
        serde_json::from_str::<Value>(&export_vial(&doc).unwrap()).unwrap(),
        source
    );

    doc.layers[0].bindings[6] = Binding::Key("KC_Y".into());
    doc.layers[0].encoders[1].cw = Binding::Key("KC_K".into());
    let exported: Value = serde_json::from_str(&export_vial(&doc).unwrap()).unwrap();

    // Check the same indexed writes as Vial GUI's restore_layout. In particular
    // a self-round-trip would fail to detect the encoder direction reversal.
    let mut expected = source;
    expected["layout"][0][5][5] = json!("KC_Y");
    expected["encoder_layout"][0][1][0] = json!("KC_K");
    assert_eq!(exported, expected);
    assert_eq!(open("sofle.vil", &exported).layers, doc.layers);
}

#[test]
fn custom_json_retains_vial_backup_and_edited_keys() {
    let mut source = sofle_backup();
    let mut doc = open("sofle.vil", &source);
    doc.layers[0].bindings[7] = Binding::Key("KC_L".into());
    doc.layers[1].encoders[1].ccw = Binding::Key("KC_H".into());
    let serialized = export_custom_json(&doc).unwrap();
    let custom: Value = serde_json::from_str(&serialized).unwrap();
    let reloaded = open("saved-config.json", &custom);
    assert_eq!(reloaded.layers, doc.layers);
    assert_eq!(reloaded.board, doc.board);

    source["layout"][0][5][4] = json!("KC_L");
    source["encoder_layout"][1][1][1] = json!("KC_H");
    assert_eq!(
        serde_json::from_str::<Value>(&export_vial(&reloaded).unwrap()).unwrap(),
        source
    );
}

#[test]
fn unfamiliar_board_preserves_sparse_matrix_and_encoder_slots() {
    let source = json!({
        "version": 1, "uid": 73562758, "layout_options": 5,
        "layout": [[[-1, "KC_A"], ["0xbaba", -1], [-1, -1]]],
        "encoder_layout": [[["KC_UP", "KC_DOWN"]]],
    });
    let doc = open("totem-360-backup.vil", &source);
    assert_eq!(doc.board.id, None);
    assert_eq!(doc.board.keys[0].matrix, Some([0, 1]));
    assert_eq!(doc.board.keys[1].matrix, Some([1, 0]));
    assert_eq!(doc.board.encoder_indices(), vec![2]);
    assert_eq!(
        serde_json::from_str::<Value>(&export_vial(&doc).unwrap()).unwrap(),
        source
    );
}

#[test]
fn rejects_missing_metadata_changed_geometry_and_unsupported_edits() {
    let fresh = KeymapDoc::default_for(BoardId::Sofle.build());
    assert!(
        export_vial(&fresh)
            .unwrap_err()
            .contains("backup saved by Vial")
    );
    let mut fixture = sofle_backup();
    fixture.as_object_mut().unwrap().remove("layout_options");
    assert!(
        export_vial(&open("sofle.vil", &fixture))
            .unwrap_err()
            .contains("layout settings")
    );

    let fixture = sofle_backup();
    let mut doc = open("sofle.vil", &fixture);
    doc.board.keys[11].matrix = doc.board.keys[6].matrix;
    assert!(export_vial(&doc).unwrap_err().contains("Two keys"));
    doc.board.keys[11].matrix = Some([20, 20]);
    assert!(export_vial(&doc).unwrap_err().contains("no longer matches"));

    let mut doc = open("sofle.vil", &fixture);
    doc.macros[0].steps.clear();
    assert!(export_vial(&doc).unwrap_err().contains("Edit macros"));

    let mut doc = open("sofle.vil", &fixture);
    doc.layers[0].bindings[6] = Binding::Key("KC_UNKNOWN".into());
    assert!(export_vial(&doc).unwrap_err().contains("matrix 5,5"));

    let mut doc = open("sofle.vil", &fixture);
    doc.layers[0].bindings[6] = Binding::MomentaryLayer(3);
    assert!(export_vial(&doc).unwrap_err().contains("MO(3)"));
}

#[test]
fn rejects_inconsistent_backup_shapes_before_restore() {
    let mut fixture = sofle_backup();
    fixture["layout"][1][3][1] = json!(-1);
    assert!(
        DeviceLayout::parse(&fixture)
            .err()
            .unwrap()
            .contains("addresses")
    );

    let mut fixture = sofle_backup();
    fixture["key_override"][0]
        .as_object_mut()
        .unwrap()
        .remove("negative_mod_mask");
    assert!(
        export_vial(&open("sofle.vil", &fixture))
            .unwrap_err()
            .contains("key override")
    );

    let mut fixture = sofle_backup();
    fixture["encoder_layout"][0][0][0] = json!(-1);
    assert!(
        export_vial(&open("sofle.vil", &fixture))
            .unwrap_err()
            .contains("missing slots")
    );
}
