//! Exercise the accepted metadata through both file rows and inspector controls.
use super::*;
use crate::system::overview::{
    self, Focus,
    testing::{full_strips, panel},
};
use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use little_clip_core::kernel_interface::{Filesystem, Kind};

impl Fixture {
    fn snapshot(&self, root: &Path) -> Document {
        let mut doc = self.document();
        doc.path = root.into();
        doc.kind = Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        };
        doc.interface_directory = true;
        doc.generation = 50;
        collect_with(
            &mut doc,
            root,
            &mut Reads::fixture(self.values.clone()),
            &mut |_| {},
            &self.classes,
        );
        doc.stamp_fact_generations();
        doc
    }
}

#[test]
fn volume_and_controller_sizes_stay_scoped_to_their_own_objects() {
    let mut fixture = Fixture::new();
    fixture
        .values
        .insert(fixture.ubi.join("eraseblock_size"), b"1024".to_vec());
    let mut doc = fixture.snapshot(&fixture.volume);
    let controller = fixture.snapshot(&fixture.ubi);
    assert!(ui::headline(&doc).unwrap().contains("3.0 KiB reserved"));
    assert!(
        ui::headline(&controller)
            .unwrap()
            .contains("2.0 KiB available")
    );
    for width in [264., 740.] {
        let mut h = panel(&doc, width);
        h.run();
        h.get_by_label("Inspect Logical block size · 768 B");
        h.get_by_label("Inspect Logical block size · 1.0 KiB");
        h.get_by_label("Inspect Dynamic capacity · 3.0 KiB").click();
        h.run();
        assert_eq!(
            h.state().query,
            "Data bytes (static payload; dynamic capacity)"
        );
        assert!(h.query_by_label_contains("Static payload").is_none());
        let mut h = panel(&controller, width);
        h.run();
        h.get_by_label_contains("ubi0_1 · root-volume");
        h.get_by_label("Inspect Good blocks · 8").click();
        h.run();
        assert_eq!(h.state().query, "Good physical eraseblocks");
    }
    let size = doc
        .facts
        .iter()
        .position(|f| f.source == fixture.volume.join("eraseblock_size"))
        .unwrap();
    for (generation, retained) in [(Some(49), false), (None, false), (Some(50), true)] {
        doc.facts[size].observed_generation = generation;
        doc.facts[size].retained = retained;
        assert!(!ui::headline(&doc).unwrap().contains("reserved"));
        let mut h = panel(&doc, 280.);
        h.run();
        h.get_by_label_contains("Logical reservation unavailable");
        assert!(
            h.query_by_label("Inspect Logical block size · 768 B")
                .is_none()
        );
    }
    doc.topology.as_mut().unwrap().retained = true;
    assert!(ui::headline(&doc).is_none());
    fixture
        .values
        .insert(fixture.ubi.join("avail_eraseblocks"), b"0".to_vec());
    let zero = fixture.snapshot(&fixture.ubi);
    assert!(ui::headline(&zero).unwrap().contains("0 B available"));
    fixture.values.insert(
        fixture.ubi.join("avail_eraseblocks"),
        u64::MAX.to_string().into_bytes(),
    );
    let overflow = fixture.snapshot(&fixture.ubi);
    assert!(!ui::headline(&overflow).unwrap().contains("available"));
}

#[test]
fn static_payload_flags_and_out_of_range_data_are_explicit() {
    let mut fixture = Fixture::new();
    for (name, value) in [
        ("type", "static"),
        ("data_bytes", "2304"),
        ("upd_marker", "1"),
        ("corrupted", "0"),
    ] {
        fixture
            .values
            .insert(fixture.volume.join(name), value.as_bytes().to_vec());
    }
    let doc = fixture.snapshot(&fixture.volume);
    for frame in full_strips(&doc, [54., 216., 780.]) {
        if frame.rect.width() == 780. {
            assert!(frame.labels.iter().any(|s| s.contains("4 × 768 B")));
            assert!(frame.labels.iter().any(|s| s == "Update marker"));
            assert!(frame.labels.iter().any(|s| s == "Set"));
        }
    }
    let mut h = panel(&doc, 272.);
    h.run();
    h.get_by_label_contains("Beyond payload");
    h.get_by_label_contains("Contents are unverified");
    h.get_by_label("Inspect Update marker · Set").click();
    h.run();
    assert_eq!(h.state().query, "Kernel update marker");
    fixture
        .values
        .insert(fixture.volume.join("upd_marker"), b"0".to_vec());
    let clear = fixture.snapshot(&fixture.volume);
    let mut h = panel(&clear, 272.);
    h.run();
    assert!(
        h.query_by_label_contains("Contents are unverified")
            .is_none()
    );
    fixture
        .values
        .insert(fixture.volume.join("corrupted"), b"1".to_vec());
    fixture
        .values
        .insert(fixture.volume.join("data_bytes"), b"4096".to_vec());
    let over = fixture.snapshot(&fixture.volume);
    let mut h = panel(&over, 272.);
    h.run();
    h.get_by_label_contains("Payload exceeds");
    h.get_by_label_contains("Contents are unverified");
    assert!(h.query_by_label_contains("Beyond payload").is_none());
}

#[test]
fn flash_rows_keep_the_range_map_and_filter_current_counter_fields() {
    let mut fixture = Fixture::new();
    fixture
        .values
        .insert(fixture.master.join("ecc_failures"), b"2".to_vec());
    let doc = fixture.snapshot(&fixture.master);
    for frame in full_strips(&doc, [68., 320., 980.]) {
        assert!(frame.labels.iter().any(|s| s.contains("rootfs")));
        if frame.rect.width() == 980. {
            assert!(frame.labels.iter().any(|s| s == "ECC failures"));
            assert!(frame.labels.iter().any(|s| s == "Major erase size"));
        }
    }
    for width in [276., 758.] {
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(vec2(width, 1400.))
            .build_ui_state(
                |ui, focus| {
                    let palette = clip_ui::ui_appearance::palette_for_ui(ui);
                    assert!(overview::inspector(
                        ui,
                        &doc,
                        palette,
                        focus,
                        &Default::default()
                    ));
                    assert!(ui.min_rect().width() <= width + 1.);
                },
                Focus::default(),
            );
        h.run();
        h.get_by_label_contains("4 × 256 B");
        h.get_by_label("Inspect ECC failures · 2").click();
        h.run();
        assert_eq!(h.state().query, "ECC failures (aggregate)");
        h.get_by_label("Kernel write flag").click();
        h.run();
        assert_eq!(h.state().query, "Kernel flash write capability");
    }
    let partition = fixture.snapshot(&fixture.partition);
    let wide = full_strips(&partition, [64., 260., 810.]);
    for frame in wide.iter().filter(|frame| frame.rect.width() == 810.) {
        assert!(frame.labels.iter().any(|s| s == "Bad blocks"));
        assert!(!frame.labels.iter().any(|s| s == "Major erase size"));
    }
}
