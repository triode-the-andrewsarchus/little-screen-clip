use super::{Host, Result};
use crate::tools::settings::JsonFile;
use little_clip_core::config::get_user_config_path;
use std::path::Path;

#[derive(Clone)]
pub(super) struct Book {
    pub hosts: Vec<Host>,
    file: JsonFile,
}

impl Book {
    pub fn load() -> Result<Self> {
        let path = get_user_config_path()
            .ok_or("No user configuration directory")?
            .with_file_name("wake-devices.json");
        Self::read(&path)
    }
    fn read(path: &Path) -> Result<Self> {
        let (file, hosts) = JsonFile::read(path)?;
        Ok(Self { file, hosts })
    }
    pub fn write(mut self) -> Result<Self> {
        self.file.write(&self.hosts)?;
        Ok(self)
    }
}

#[test]
fn saved_devices_round_trip_and_reject_stale_edits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config/wake-devices.json");
    let mut book = Book::read(&path).unwrap();
    book.hosts.push(Host {
        name: "Music".into(),
        mac: "02:11:22:33:44:55".into(),
        ..Default::default()
    });
    let stale = book.write().unwrap();
    let mut fresh = Book::read(&path).unwrap();
    assert_eq!(fresh.hosts[0].name, "Music");
    fresh.hosts.clear();
    fresh.write().unwrap();
    assert!(stale.write().is_err());
    assert!(Book::read(&path).unwrap().hosts.is_empty());
}

#[test]
fn a_tall_library_exposes_later_devices_with_the_editor_still_visible() {
    use super::{AppPalette, Links, Wake};
    use egui_kittest::{Harness, kittest::Queryable};

    let dir = tempfile::tempdir().unwrap();
    let mut book = Book::read(&dir.path().join("devices.json")).unwrap();
    book.hosts = (1..=12)
        .map(|i| Host {
            name: format!("Studio {i}"),
            mac: format!("02:11:22:33:44:{i:02X}"),
            ..Default::default()
        })
        .collect();
    let mut wake = Wake {
        book: Some(book),
        ..Default::default()
    };
    wake.inventory.result = Some(Err("Offline".into()));
    let mut h = Harness::builder()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .with_size([1620., 1120.])
        .build_ui_state(
            |ui, app| app.show(ui, &Links::default(), &AppPalette::default()),
            wake,
        );
    h.get_by_label("Studio 12").click();
    h.run();
    assert_eq!(h.state().selected, Some(11));
    h.get_by_label("Edit device");
    h.get_by_label("Local suggestions");
    assert!(h.state().history.is_empty());
}

#[test]
fn device_save_completes_without_rendering_the_wake_page_again() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("devices.json");
    let mut wake = super::Wake {
        book: Some(Book::read(&path).unwrap()),
        edit: Host {
            name: "Studio".into(),
            mac: "02:11:22:33:44:55".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let ctx = egui::Context::default();
    wake.store(&ctx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while wake.poll_save(&ctx) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(wake.writer.error, None);
    assert_eq!(wake.selected, Some(0));
    assert_eq!(Book::read(&path).unwrap().hosts[0].name, "Studio");
}
