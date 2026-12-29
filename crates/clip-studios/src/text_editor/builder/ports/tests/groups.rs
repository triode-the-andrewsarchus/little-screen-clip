use super::*;

#[test]
fn bundle_roles_reverse_counterflow_without_implicitly_grouping_declarations() {
    for (source, role) in [(MODULE, Direction::Input), (ENTITY, Direction::Output)] {
        let p = page(source);
        for preset in Bundle::ALL {
            let form = Form {
                bundle: preset,
                section: preset.title().into(),
                name: preset.prefix().into(),
                dir: role,
                width: Width::Parameter("WIDTH".into()),
                ..Form::default()
            };
            let next = p.add_bundle(source, &form).unwrap();
            let q = page(&next);
            assert_eq!(q.sections.len(), p.sections.len() + 1);
            let first = p.ports.len();
            let pins = &q.ports[first..];
            let groups = &q.groups[p.groups.len()..];
            assert_eq!(groups[0].dir, role);
            assert_eq!(pins.len(), groups.len());
            let last = groups.last().unwrap().dir;
            assert_eq!(last == role, preset == Bundle::Clock);
            if preset == Bundle::Stream {
                assert_eq!(groups[0].width(&next, p.vhdl), form.width);
                assert_eq!(groups[1].width(&next, p.vhdl), Width::Bits(1));
                assert_eq!(pins[2].name, "stream_ready");
            }
            assert!(q.add_bundle(&next, &form).is_none());
            verified(&next);
        }
    }
}

#[test]
fn headings_and_named_sections_move_with_contents_and_leave_the_last_slot_unterminated() {
    let p = page(STREAM);
    let next = p.exchange_sections(STREAM, 2, 1).unwrap();
    let q = page(&next);
    assert_eq!(q.ports[2].name, "tx_data");
    assert!(next.contains("input wire tx_ready,\n  //# {{control|Receiver}}"));
    assert!(next.ends_with("output wire rx_ready\n);\nendmodule\n"));
    assert_eq!(q.exchange_sections(&next, 1, 2).unwrap(), STREAM);
    assert!(page(MODULE).exchange_sections(MODULE, 0, 1).is_none());
    let s = STREAM.replace("rx_ready,", "rx_ready, // external comment");
    assert!(page(&s).exchange_sections(&s, 1, 2).is_none());
    verified(&next);
}

#[test]
fn duplicate_preserves_the_declared_type_and_chooses_unique_names() {
    let p = page(COMPONENT);
    let (next, name) = p.duplicate(COMPONENT, 2).unwrap();
    assert_eq!(name, "right_in_copy");
    assert_eq!(
        next,
        COMPONENT.replace(
            "result : out",
            "right_in_copy : in std_logic_vector(WIDTH-1 downto 0);\n      result : out"
        )
    );
    let (_, again) = page(&next).duplicate(&next, 2).unwrap();
    assert_eq!(again, "right_in_copy_2");
    verified(&next);
}

#[test]
fn cancel_restores_the_previous_form_without_claiming_escape_on_an_idle_sheet() {
    let mut ports = Ports::parse(MODULE).unwrap();
    ports.select(MODULE, Some(Target::Pin(5)));
    assert!(!ports.owns_escape());
    ports.form.name = "draft".into();
    assert!(ports.owns_escape());
    ports.cancel();
    assert_eq!(ports.form.name, "bus_io");
    ports.create(MODULE, Target::NewParameter);
    assert_eq!(ports.form.link, Some(5));
    assert_eq!(ports.form.value, "4");
    assert_eq!(ports.form.name, "BUS_IO_WIDTH");
    assert!(ports.owns_escape());
    ports.cancel();
    assert_eq!(ports.selected, None);
    assert!(!ports.owns_escape());
}

#[test]
fn output_defaults_and_ambiguous_types_do_not_offer_a_width_grip() {
    let source = ENTITY.replace("enable : in std_logic;", "enable : in std_logic := '1';");
    let p = page(&source);
    let mut form = Form::read(&source, &p, Target::Pin(2));
    form.width = Width::Bits(16);
    assert!(p.edit(&source, 2, &form).is_none());
    assert!(!p.groups[2].editable_width(&source, true));
    let p = page(COMPONENT);
    assert!(!p.groups[2].editable_width(COMPONENT, true));
}
#[test]
fn compact_paper_cannot_cover_the_toolbar_or_the_gesture_hint() {
    let mut editor = Ports::parse(STREAM).unwrap();
    let mut view = View::default();
    view.docked = true;
    let viewport = Rect::from_min_size(egui::Pos2::ZERO, vec2(471., 460.));
    let input = egui::RawInput {
        screen_rect: Some(viewport),
        ..Default::default()
    };
    let output = clip_ui::test_support::run_frame(&egui::Context::default(), input, |ctx| {
        ctx.root_ui(|ui| {
            crate::shell::StudioPanelLayout::show_region(ui, viewport, |ui| {
                let sheet = drawing::plane::Page {
                    source: STREAM,
                    palette: &AppPalette::default(),
                    frame: None,
                    failed: false,
                };
                editor.show(ui, &mut view, sheet);
            });
        });
    });
    let paper = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect)
                if rect.fill == egui::Color32::WHITE && rect.rect.width() > 400. =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("expected a full-width sheet");
    assert!(
        paper.top() >= 30.,
        "sheet overlaps the toolbar at {paper:?}"
    );
    assert!(
        paper.bottom() <= viewport.bottom() - 40.,
        "sheet left no room for the footer at {paper:?}"
    );
}
